import type { ComponentProps } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, expect, it, vi } from "vitest";
import { RunStrip } from "@/features/workflows/run-strip";
import { prefs } from "@/kit/prefs";

const ops = vi.hoisted(() => ({ read: vi.fn(), receipts: true }));
vi.mock("@/engine", async (original) => ({
  ...(await original<typeof import("@/engine")>()),
  useOp: ops.read,
  useAction: () => ({ mutate: vi.fn() }),
  useHas: () => true,
}));
vi.mock("@/shell/role", () => ({ useMay: (op: string) => op !== "receipts.get" || ops.receipts }));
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
  ops.receipts = true;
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
      receipts: [],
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

it("offers false and zero outputs, distinguishes trials and hides missing results", () => {
  function completed(output: unknown, mode = "live") {
    const query = {
      data: {
        id: "a",
        state: "done",
        waits: [],
        hands: [],
        mode,
        output,
        cause: { source: "manual", by: "owner" },
        created_at: 1,
      },
    } as unknown as ComponentProps<typeof RunStrip>["query"];
    return renderToStaticMarkup(<RunStrip query={query} onStep={vi.fn()} />);
  }
  expect(completed(false)).toContain("Run result");
  expect(completed(0)).toContain("Run result");
  expect(completed(null)).not.toContain("Run result");
  prefs.set({ ...initial, language: "hi" });
  expect(completed([])).toContain("रन का नतीजा");
  expect(completed({ count: 0 }, "dry")).toContain("आज़माइश का नतीजा");
});

it("puts the uncertain pass ahead of stale retry advice on a failed run", () => {
  ops.read.mockReturnValue({
    data: { what: "A separate check failed.", fixes: [{ kind: "retry", text: "Try again now." }] },
  });
  const render = (state: string, waiting: boolean) => {
    const query = {
      data: {
        id: "workflow_a",
        workspace_id: "ws_a",
        state: "failed",
        hands: [],
        cause: { source: "manual", by: "owner" },
        created_at: 1,
        definition: {
          nodes: [
            { id: "outer", title: "Regions", kind: "each" },
            { id: "inner", title: "Orders", kind: "each" },
            { id: "write", title: "File order", kind: "http" },
          ],
        },
        waits: waiting ? [{ kind: "receipt", key: "receipt:lost", node_id: "write" }] : [],
        receipts: [
          { id: "old", state: "confirmed", step: "write@outer:1/inner:1" },
          { id: "lost", state, step: "write@outer:0/inner:1" },
        ],
      },
    } as unknown as ComponentProps<typeof RunStrip>["query"];
    return renderToStaticMarkup(<RunStrip query={query} onStep={vi.fn()} />);
  };
  const pending = render("uncertain", true);
  expect(pending).toContain("Check what happened");
  expect(pending).toContain("File order (pass 1 of Regions and pass 2 of Orders)");
  expect(pending).not.toContain("Go on from there");
  expect(pending).not.toContain("Try again now.");
  expect(render("uncertain", false)).toContain("Check what happened");
  ops.receipts = false;
  const restricted = render("uncertain", true);
  expect(restricted).toContain("Ask the owner to check this action");
  expect(restricted).not.toContain("Check what happened");
  expect(restricted).not.toContain("Go on from there");
  ops.receipts = true;
  expect(render("sending", false)).not.toContain("Go on from there");
  expect(render("confirmed", true)).not.toContain("Go on from there");
  expect(render("confirmed", false)).toContain("Go on from there");
  prefs.set({ ...initial, language: "hi" });
  expect(render("uncertain", true)).toContain("देखें क्या हुआ");
  expect(render("uncertain", true)).toContain("File order (Regions का चक्र 1 और Orders का चक्र 2)");
  expect(render("not_done", false)).toContain("वहीं से आगे बढ़ाएँ");
});
