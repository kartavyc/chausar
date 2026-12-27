import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, expect, it, vi } from "vitest";
import type { RoutineCard as Card } from "@/contracts";
import { RoutineCard } from "@/features/chat/routine-card";
import { prefs } from "@/kit/prefs";

const state = vi.hoisted(() => ({ read: vi.fn() }));
vi.mock("@/engine", async (original) => ({
  ...(await original<typeof import("@/engine")>()),
  useOp: state.read,
}));
vi.mock("@/kit/time", async (original) => ({
  ...(await original<typeof import("@/kit/time")>()),
  Time: ({ at }: { at: number }) => <time>{at}</time>,
}));
const original = prefs.get();
afterEach(() => prefs.set(original));

function card(part: Partial<Card>) {
  state.read.mockReturnValue({
    data: { routine_id: "rtn_1", title: "Count seedlings", paused: false, status: "waiting", ...part },
  });
  return renderToStaticMarkup(<RoutineCard id="rwk_1" />);
}

it("reads its own card and refreshes when the routine or its run changes", () => {
  card({});
  expect(state.read).toHaveBeenCalledWith(
    "runs.routine_card",
    { id: "rwk_1" },
    { topics: ["runs", "routines", "workflow_runs", "routine_cards"] },
  );
});

it("says where the routine stands through to the end", () => {
  expect(card({ next_at: 3_600_000 })).toContain("Not started yet");
  expect(card({ paused: true })).toContain("The routine is paused.");
  expect(card({ status: "running" })).toContain("Running");
  const done = card({ status: "done", said: "Six seedlings." });
  expect(done).toContain("Done");
  expect(done).toContain("Six seedlings.");
  expect(card({ status: "failed", said: "The shed is locked." })).toContain("Did not work");
  expect(card({ status: "closed" })).toContain("No longer waiting");
});

it("translates its own words and never the report", () => {
  prefs.set({ ...original, language: "hi" });
  const html = card({ status: "done", said: "Done" });
  expect(html).toContain("नियमित काम");
  expect(html).toContain(">Done<");
});

it("says so when the card cannot be read", () => {
  state.read.mockReturnValue({ data: undefined, isPending: false });
  expect(renderToStaticMarkup(<RoutineCard id="rwk_2" />)).toContain("This routine could not be loaded.");
});
