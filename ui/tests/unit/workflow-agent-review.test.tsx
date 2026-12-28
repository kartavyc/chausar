import type { ComponentProps } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, expect, it, vi } from "vitest";
import { RunStrip } from "@/features/workflows/run-strip";
import { prefs } from "@/kit/prefs";

const ops = vi.hoisted(() => ({ read: vi.fn() }));
vi.mock("@/engine", async (original) => ({
  ...(await original<typeof import("@/engine")>()),
  useOp: ops.read,
  useCall: () => vi.fn(),
  useHas: () => true,
}));
vi.mock("@/shell/role", () => ({ useMay: () => true }));
vi.mock("@/shell/panel", () => ({ canOpen: () => true, openPanel: vi.fn() }));
vi.mock("@/kit/time", async (original) => ({
  ...(await original<typeof import("@/kit/time")>()),
  Time: ({ at }: { at: number }) => <time>{at}</time>,
}));
vi.mock("@/features/workflows/another-trial", () => ({ AnotherTrial: () => null }));
vi.mock("@/features/workflows/run-origin", () => ({ RunOrigin: () => null }));
vi.mock("@/features/workflows/names", () => ({ useNames: () => ({}) }));

const initial = prefs.get();
afterEach(() => {
  prefs.set(initial);
  ops.read.mockReset();
});

function strip(recovered: boolean, canReadRun = true) {
  ops.read.mockImplementation((op) => {
    if (op === "runs.get") return { data: canReadRun ? { id: "run_original", workspace_id: "ws_a" } : null };
    if (recovered)
      return {
        data: {
          what: "The agent finished its work.",
          fixes: [{ kind: "retry", text: "Use the agent's result to continue the workflow." }],
        },
      };
    return {
      data: {
        what: "An approved tool may have run.",
        fixes: [
          {
            kind: "answer",
            target: "run_original",
            text: "Check what the agent did, add a note when continuing its work, and wait for it to finish.",
          },
        ],
      },
    };
  });
  type Query = ComponentProps<typeof RunStrip>["query"];
  const query = {
    data: {
      id: "workflow_a",
      workspace_id: "ws_a",
      state: "failed",
      waits: [],
      hands: [],
      cause: { source: "manual", by: "owner" },
      created_at: 1,
    },
  } as unknown as Query;
  return renderToStaticMarkup(<RunStrip query={query} onStep={vi.fn()} />);
}

it("offers the original agent review until the workflow can consume the result", () => {
  const blocked = strip(false);
  expect(ops.read).toHaveBeenCalledWith("runs.get", { id: "run_original" }, { enabled: true });
  expect(blocked).toContain("Review the agent&#x27;s work");
  expect(blocked).toContain("add a note");
  expect(blocked).not.toContain("Go on from there");
  expect(strip(false, false)).not.toContain("Review the agent&#x27;s work");

  const ready = strip(true);
  expect(ready).toContain("Go on from there");
  expect(ready).not.toContain("add a note");
});

it("shows the review path and note guidance in Hindi", () => {
  prefs.set({ ...initial, language: "hi" });
  const blocked = strip(false);
  expect(blocked).toContain("एजेंट के काम की समीक्षा करें");
  expect(blocked).toContain("उसका काम आगे बढ़ाते समय एक नोट जोड़ें");
  expect(strip(true)).toContain("एजेंट का काम पूरा हो गया।");
});
