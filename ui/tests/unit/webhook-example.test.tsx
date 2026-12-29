import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, expect, it, vi } from "vitest";
import { filterNumber, hookExample } from "@/features/workflows/hook-example";
import { HookFilters } from "@/features/workflows/hook-filters";
import { previewMessage, WebhookPreview } from "@/features/routines/webhook-preview";
import { prefs } from "@/kit/prefs";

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
