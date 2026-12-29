import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, expect, it, vi } from "vitest";
import { filterNumber, hookExample } from "@/features/workflows/hook-example";
import { HookFilters } from "@/features/workflows/hook-filters";
import { previewMessage, WebhookPreview } from "@/features/routines/webhook-preview";
import { prefs } from "@/kit/prefs";
import githubCases from "../../../crates/workflows/tests/fixtures/github_examples.json";

const engine = vi.hoisted(() => ({ supported: vi.fn(), call: vi.fn() }));
vi.mock("@/engine", () => ({ useCall: () => engine.call, useHas: engine.supported }));

const original = prefs.get();
afterEach(() => prefs.set(original));

const only = [
  { path: "type", equals: "lead.created" },
  { path: "data.city", equals: "Pune" },
  { path: "/items/0/price~1unit", equals: 2.5 },
  { path: "/items/0/~0available", equals: false },
  { path: "/data/previous.id", equals: null },
];
const draft = { title: "New enquiries", prompt: "Summarise the enquiry.", agent_id: "agt_demo", only };

it("builds examples from the original types and safely decodes pointer components once", () => {
  expect(JSON.parse(hookExample(only))).toEqual({
    type: "lead.created",
    data: { city: "Pune", "previous.id": null },
    items: [{ "price/unit": 2.5, "~available": false }],
  });
  const unusual = JSON.parse(
    hookExample([
      { path: "/__proto__/~01", equals: true },
      { path: "/constructor/999999999", equals: "false" },
      { path: "data.0", equals: "0" },
      { path: "/", equals: null },
    ]),
  );
  expect(Object.hasOwn(unusual, "__proto__")).toBe(true);
  expect(unusual.__proto__).toEqual({ "~1": true });
  expect(unusual.constructor).toEqual({ "999999999": "false" });
  expect(unusual.data).toEqual({ "0": "0" });
  expect(unusual[""]).toBeNull();
  expect(JSON.parse(hookExample([{ path: "/0", equals: true }]))).toEqual([true]);
  expect(JSON.parse(hookExample([])).type).toBe("order.created");
});

it("blocks overlapping fields, malformed pointers and unfinished numbers", () => {
  for (const path of [
    "data..city",
    "/data/~",
    "/data/~2",
    "/data/previous.id",
    "data",
    "/data/city",
    "/data/previous.id/x",
    "/data/city/x",
    "/अ".repeat(70),
  ]) {
    expect(hookExample([...only, { path, equals: "a" }])).toBe("");
  }
  for (const text of ["", " ", "-", "01", "1.", "NaN", "1e999", "0x11", "9007199254740992"])
    expect(filterNumber(text)).toBeUndefined();
  expect(filterNumber("-2.5")).toBe(-2.5);
  expect(filterNumber("0")).toBe(0);
});

it("shows a bilingual preview without sending on open and distinguishes absent fields", () => {
  engine.supported.mockReturnValue(true);
  for (const language of ["en", "hi"] as const) {
    prefs.set({ ...original, language });
    const hi = language === "hi";
    const markup = renderToStaticMarkup(
      <>
        <HookFilters rules={only} change={() => {}} />
        <WebhookPreview draft={draft} example={hookExample(only)} />
      </>,
    );
    expect(markup).toContain(hi ? "मिलान की संख्या" : "Matches number");
    expect(markup).toContain(hi ? "उदाहरण जाँचें" : "Check example");
    expect(markup).toContain("/price~1unit");
    expect(markup).toContain("2.5");
    expect(previewMessage({ status: "missing", index: 4 }, draft)).toContain(
      hi ? "फ़ील्ड नहीं मिला" : "is missing",
    );
    expect(previewMessage({ status: "different", index: 4 }, draft)).toContain("/data/previous.id");
    expect(previewMessage({ status: "match" }, draft)).toContain(
      hi ? "नियमित काम नहीं चला" : "No routine ran",
    );
  }
  expect(engine.call).not.toHaveBeenCalled();
  engine.supported.mockReturnValue(false);
  expect(renderToStaticMarkup(<WebhookPreview draft={draft} example="{}" />)).toBe("");
});

it("uses the signed GitHub field shapes exercised by the delivery tests", () => {
  for (const { only, example } of githubCases)
    expect(JSON.parse(hookExample(only, "body_signature"))).toEqual(example);
});

it("keeps ordinary JSON keys literal, including signed application events", () => {
  const rules = [{ path: "pull_request", equals: 42 }];
  for (const check of ["signature", "secret", undefined] as const)
    expect(JSON.parse(hookExample(rules, check))).toMatchObject({ pull_request: 42 });
  const ordinary = [
    { path: "event", equals: "order.created" },
    { path: "from", equals: "Pune" },
  ];
  expect(hookExample(ordinary, "body_signature")).toBe(hookExample(ordinary));
  expect(hookExample(only, "body_signature")).toBe(hookExample(only));
  const literal = [{ path: "/pull_request", equals: 42 }];
  expect(hookExample(literal, "body_signature")).toBe(hookExample(literal));
});

it("explains how to match a GitHub number in both languages before checking", () => {
  engine.supported.mockReturnValue(true);
  const only = [{ path: "pull_request", equals: 42 }];
  const example = hookExample(only);
  for (const language of ["en", "hi"] as const) {
    prefs.set({ ...original, language });
    const preview = (check: "body_signature" | "signature") =>
      renderToStaticMarkup(<WebhookPreview draft={{ ...draft, check, only }} example={example} />);
    const markup = preview("body_signature");
    expect(markup).toContain(language === "hi" ? "टेक्स्ट" : "Text");
    expect(markup).toContain(language === "hi" ? "संख्या" : "Number");
    expect(markup).toContain("/pull_request/number");
    expect(markup).toContain(language === "hi" ? "दूसरे ऐप का उदाहरण" : "Use a non-GitHub example");
    expect(markup).toContain("&quot;number&quot;: 42");
    expect(markup).not.toContain("&quot;pull_request&quot;: 42");
    expect(preview("signature")).not.toContain("/pull_request/number");
  }
  expect(engine.call).not.toHaveBeenCalled();
});

it("uses signed fields for inferred events and preserves explicit pointer values", () => {
  const sample = (values: Record<string, string | number | boolean>) =>
    JSON.parse(
      hookExample(
        Object.entries(values).map(([path, equals]) => ({ path, equals })),
        "body_signature",
      ),
    );
  expect(sample({ pull_request: "75" }).pull_request.number).toBe(75);
  expect(sample({ pull_request: 86 }).pull_request.number).toBe(86);
  expect(sample({ repository: "demo/store", branch: "nightly", result: "failure" })).toMatchObject({
    workflow_run: {
      head_branch: "nightly",
      head_repository: { full_name: "demo/store" },
      conclusion: "failure",
    },
  });
  expect(sample({ event: "issues", from: "jay", "/sender/login": "asha", "/branch": true })).toMatchObject({
    issue: { number: 42 },
    sender: { login: "asha" },
    branch: true,
  });
  expect(sample({ event: "check_run", pull_request: "7", branch: "release" })).toMatchObject({
    check_run: { check_suite: { head_branch: "release", pull_requests: [{ number: 7 }] } },
  });
  expect(sample({ event: "workflow_job", workflow: "Build" }).workflow_job.workflow_name).toBe("Build");
  expect(sample({ event: "status", branch: "current" }).branches).toEqual([{ name: "current" }]);
  expect(sample({ event: "deployment_status", result: "failure" }).deployment_status.state).toBe("failure");
  expect(sample({ event: "pull_request_review" }).review.id).toBe(101);
  expect(sample({ event: "pull_request_review_comment" }).comment.id).toBe(101);
  expect(sample({ event: "create", branch: "fix" })).toMatchObject({
    ref: "fix",
    ref_type: "branch",
    master_branch: "main",
  });
  expect(sample({ event: "delete", branch: "fix" })).not.toHaveProperty("master_branch");
});
