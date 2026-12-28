import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, expect, it, vi } from "vitest";
import type { WorkflowCurrentRetryReview, WorkflowRunView } from "@/contracts";
import { CurrentRetry, RetryReview } from "@/features/workflows/current-retry";
import { prefs } from "@/kit/prefs";

const env = vi.hoisted(() => ({ owner: true, available: true, workspace: "ws_a", live: 2 }));
vi.mock("@/engine", async (original) => ({
  ...(await original<typeof import("@/engine")>()),
  useHasAll: () => env.available,
  useWorkspace: () => ({ id: env.workspace }),
  useOp: () => ({ data: { id: "wf_a", state: "live", live_version: env.live } }),
}));
vi.mock("@/shell/role", () => ({ useOwner: () => env.owner }));

const source = {
  id: "run_a",
  version: 1,
  mode: "live",
  workflow_id: "wf_a",
  workspace_id: "ws_a",
  error: { node_id: "shape" },
  definition: {
    nodes: [
      { id: "outer", kind: "each", title: "Regions" },
      { id: "inner", kind: "each", title: "Requests" },
      { id: "shape", kind: "transform", title: "Prepare amount" },
      { id: "first", kind: "tool", title: "Send acknowledgement", config: { tool: "shop.send" } },
    ],
  },
} as unknown as WorkflowRunView;
const review: Extract<WorkflowCurrentRetryReview, { status: "ready" }> = {
  status: "ready",
  from_version: 1,
  version: 2,
  fingerprint: "reviewed",
  failed_step: "shape",
  kept_steps: ["first"],
  changes: [
    {
      kind: "changed",
      node: "shape",
      field: "config.value",
      text: "Changed value.",
      before: "Old value",
      after: "New value",
    },
  ],
};
const initial = prefs.get();
afterEach(() => {
  prefs.set(initial);
  Object.assign(env, { owner: true, available: true, workspace: "ws_a", live: 2 });
});

it("offers a separate retry only for the owner with a different published version", () => {
  const offer = (run = source) => renderToStaticMarkup(<CurrentRetry run={run} />);
  expect(offer()).toContain("Retry with published settings");
  expect(offer({ ...source, mode: "dry" })).toBe("");
  expect(offer({ ...source, parent_step_id: "s_parent" })).toBe("");
  env.owner = false;
  expect(offer()).toBe("");
  env.owner = true;
  env.workspace = "ws_b";
  expect(offer()).toBe("");
  env.workspace = "ws_a";
  env.live = 1;
  expect(offer()).toBe("");
});

it("shows both versions, the failed step, reused results and changed values in English and Hindi", () => {
  const render = () => renderToStaticMarkup(<RetryReview review={review} run={source} />);
  const english = render();
  expect(english).toContain("Published version 2");
  expect(english).toContain("Earlier run used version 1");
  expect(english).toContain("Failed step · Prepare amount");
  expect(english).toContain("Send acknowledgement");
  expect(english).toContain("shop.send");
  expect(english).toContain("Old value");
  expect(english).toContain("New value");
  prefs.set({ ...initial, language: "hi" });
  const hindi = render();
  expect(hindi).toContain("प्रकाशित संस्करण 2");
  expect(hindi).toContain("पहले के रन में संस्करण 1 इस्तेमाल हुआ था");
  expect(hindi).toContain("असफल चरण · Prepare amount");
  expect(hindi).toContain("Prepare amount में value बदला");
});

it("distinguishes the failed pass and each carried result of a repeated step", () => {
  const render = () =>
    renderToStaticMarkup(
      <RetryReview
        review={{ ...review, failed_step: "shape@each:1", kept_steps: ["first@each:0", "first@each:1"] }}
        run={source}
      />,
    );
  const english = render();
  expect(english).toContain("Failed step · Prepare amount (pass 2)");
  expect(english).toContain("Send acknowledgement (pass 1)");
  expect(english).toContain("Send acknowledgement (pass 2)");
  expect(english.match(/shop\.send/g)).toHaveLength(2);
  prefs.set({ ...initial, language: "hi" });
  expect(render()).toContain("असफल चरण · Prepare amount (चक्र 2)");
});

it("names both nested passes for the failure and carried results in English and Hindi", () => {
  const render = () =>
    renderToStaticMarkup(
      <RetryReview
        review={{
          ...review,
          failed_step: "shape@outer:0/inner:1",
          kept_steps: ["first@outer:0/inner:0", "first@outer:0/inner:1", "first@outer:1/inner:0"],
        }}
        run={source}
      />,
    );
  const english = render();
  expect(english).toContain("Failed step · Prepare amount (pass 1 of Regions and pass 2 of Requests)");
  expect(english).toContain("Send acknowledgement (pass 1 of Regions and pass 1 of Requests)");
  expect(english).toContain("Send acknowledgement (pass 1 of Regions and pass 2 of Requests)");
  expect(english).toContain("Send acknowledgement (pass 2 of Regions and pass 1 of Requests)");
  expect(english.match(/shop\.send/g)).toHaveLength(3);
  prefs.set({ ...initial, language: "hi" });
  const hindi = render();
  expect(hindi).toContain("असफल चरण · Prepare amount (Regions का चक्र 1 और Requests का चक्र 2)");
  expect(hindi).toContain("Send acknowledgement (Regions का चक्र 1 और Requests का चक्र 1)");
  expect(hindi).toContain("Send acknowledgement (Regions का चक्र 1 और Requests का चक्र 2)");
  expect(hindi).toContain("Send acknowledgement (Regions का चक्र 2 और Requests का चक्र 1)");
});

it("keeps unknown IDs and malformed tags readable", () => {
  const markup = renderToStaticMarkup(
    <RetryReview
      review={{
        ...review,
        failed_step: "shape@outer:0/inner:no",
        kept_steps: ["missing@outer:0/unknown:1", "first@outer:0@inner:1"],
      }}
      run={source}
    />,
  );
  expect(markup).toContain("Failed step · shape@outer:0/inner:no");
  expect(markup).toContain("missing (pass 1 of Regions and pass 2 of unknown)");
  expect(markup).toContain("first@outer:0@inner:1");
});
