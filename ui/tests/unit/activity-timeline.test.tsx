import { renderToStaticMarkup } from "react-dom/server";
import { beforeEach, expect, it, vi } from "vitest";
import type { Event } from "@/contracts";
import { Timeline } from "@/features/activity/timeline";
import { prefs } from "@/kit/prefs";

const fixture = vi.hoisted(() => ({
  allowed: new Set<string>(),
  answers: new Map<string, unknown>(),
  errors: new Set<string>(),
  owner: true,
  reads: vi.fn(),
}));
vi.mock("@/engine", () => ({
  useWorkspace: () => ({ id: "studio" }),
  useOperations: () => ({ data: fixture.allowed }),
  useOp: (
    op: string,
    input: unknown,
    options: { enabled?: boolean; select?: (list: Event[]) => Event[] },
  ) => {
    if (options.enabled !== false) fixture.reads(op, input);
    const data = fixture.answers.get(op) ?? [];
    // A disabled query may still have the previous reader's cached answer.
    return {
      data: options.select ? options.select(data as Event[]) : data,
      error: fixture.errors.has(op) ? { message: "Access changed" } : undefined,
    };
  },
}));
vi.mock("@/shell/role", () => ({
  useRole: () => (fixture.owner ? "owner" : "viewer"),
  useCan: () => (op: string) => fixture.allowed.has(op),
}));
vi.mock("@/shell/panel", () => ({ canOpen: () => true, openPanel: vi.fn() }));
vi.mock("@/kit", async (original) => ({
  ...(await original<typeof import("@/kit")>()),
  Time: ({ at }: { at: number }) => <time dateTime={new Date(at).toISOString()} />,
}));
const at = Date.UTC(2026, 11, 29, 8);
const local = { workspace_id: "studio" };
function event(seq: number, topic: string, kind: string, data: object = {}, actor = "owner"): Event {
  return { ...local, seq, topic, kind, actor, data, entity_id: topic + "-1", at: at + seq };
}
const render = () => renderToStaticMarkup(<Timeline />);
beforeEach(() => {
  const original = prefs.get();
  prefs.set({ ...original, language: "en" });
  fixture.owner = true;
  fixture.errors.clear();
  fixture.reads.mockClear();
  fixture.allowed = new Set([
    "activity.list",
    "runs.list",
    "runs.get",
    "runs.resume",
    "agents.list",
    "people.list",
    "tasks.get",
    "receipts.get",
    "receipts.list",
    "approvals.get",
    "approvals.list",
  ]);
  fixture.answers = new Map<string, unknown>([
    [
      "activity.list",
      [
        event(9, "calendar", "booked", { start_at: at }),
        event(8, "runs", "state", { to: "done" }, "system:jobs"),
        event(7, "runs", "created", {}),
        event(6, "tasks", "state", { to: "done" }, "person:dev"),
        event(5, "tasks", "created", { title: "Confirm price" }),
        event(4, "receipts", "state", { to: "uncertain" }),
        event(3, "internal_thing", "queue_dispatched", { text: "Hidden message", name: 123 }),
        event(2, "jobs", "created", { title: "Hidden job" }),
        { ...event(1, "tasks", "updated", { title: "Other desk" }), workspace_id: "other" },
      ],
    ],
    ["agents.list", [{ ...local, id: "a", name: "Ravi" }]],
    ["people.list", [{ device_id: "dev", name: "Maya" }]],
    ["runs.list", [{ ...local, id: "runs-1", title: "Prepare proposal", agent_id: "a", state: "done" }]],
    [
      "receipts.list",
      [
        { ...local, id: "receipts-1", state: "uncertain", summary: "Invoice to Mira", updated_at: at },
        { ...local, id: "r2", state: "confirmed", summary: "Already settled", updated_at: at },
      ],
    ],
    [
      "approvals.list",
      [
        {
          ...local,
          id: "a1",
          state: "pending",
          tool: "inbox.send",
          summary: "Send quote",
          actor: { kind: "agent", agent_id: "a" },
          created_at: at,
        },
        { workspace_id: "other", state: "pending", summary: "Unrelated approval" },
      ],
    ],
  ]);
  return () => prefs.set(original);
});

it("leads with live decisions, names completed work and keeps earlier changes available", () => {
  const html = render();
  expect(html).toMatch(
    /Needs a decision.*Invoice to Mira.*Send quote.*Appointment booked.*Prepare proposal.*Confirm price/s,
  );
  expect(html).not.toContain("View receipt");
  expect(html).toContain("Agent finished work");
  expect(html).toContain("Ravi (agent)");
  expect(html).toContain("Maya");
  expect(html).toContain("Review result");
  expect(html).toContain("1 earlier update");
  expect(html).toContain(new Date(at + 8).toISOString());
  expect(html).not.toMatch(
    /calendar:|Piece of work|internal_thing|queue_dispatched|Hidden|Other desk|Unrelated approval|Already settled|Try again/,
  );
  expect(fixture.reads).toHaveBeenCalledWith("approvals.list", { state: "pending" });
  expect(fixture.reads).toHaveBeenCalledWith("receipts.list", { state: "uncertain" });
});

it("ignores cached names and controls without access, including after a failed refresh", () => {
  fixture.owner = false;
  fixture.allowed = new Set(["activity.list"]);
  const html = render();
  expect(html).toContain("Workspace owner");
  expect(html).not.toMatch(/<button|Ravi|Maya|Prepare proposal|Send quote|Invoice to Mira|Needs a decision/);
  expect(fixture.reads.mock.calls.map(([op]) => op)).toEqual(["activity.list"]);
  fixture.errors.add("activity.list");
  expect(render()).not.toContain("Confirm price");
  expect(render()).toContain("Access changed");
});

it("never infers a pending decision from old events and only suggests resuming a current, permitted attempt", () => {
  fixture.answers.set("receipts.list", []);
  fixture.answers.set("approvals.list", []);
  fixture.answers.set("activity.list", [
    event(2, "runs", "state", { to: "failed" }),
    event(1, "approvals", "created", { summary: "Old request" }),
  ]);
  const run = { ...local, id: "runs-1", state: "failed", title: "Review estimate" };
  fixture.answers.set("runs.list", [run]);
  expect(render()).toContain("Review before resuming");
  expect(render()).not.toContain("Needs a decision");
  fixture.answers.set("runs.list", [{ ...run, error: { code: "uncertain" } }]);
  expect(render()).toContain("Check what happened");
  expect(render()).not.toContain("Review before resuming");
  fixture.answers.set("runs.list", [{ ...run, workspace_id: "other" }]);
  expect(render()).not.toContain("Review estimate");
});

it("uses Hindi for event names and actions without translating the actual title", () => {
  prefs.set({ ...prefs.get(), language: "hi", theme: "dark" });
  const html = render();
  for (const text of ["मुलाक़ात तय हुई", "एजेंट ने काम पूरा किया", "अनुरोध जाँचें", "Prepare proposal"])
    expect(html).toContain(text);
  expect(html).not.toMatch(/Workspace|Updated|New message|Review result|earlier update/);
});

it("fills a missing task name only from the current board and keeps private questions out", () => {
  fixture.allowed.add("tasks.board");
  fixture.answers.set("activity.list", [
    event(2, "tasks", "state", { to: "stuck" }),
    event(1, "runs", "state", { to: "done" }),
  ]);
  fixture.answers.set("runs.list", [{ ...local, id: "runs-1", kind: "ask", title: "Private question" }]);
  fixture.answers.set("tasks.board", {
    tasks: [
      { ...local, id: "tasks-1", title: "Check the sample" },
      { workspace_id: "other", id: "tasks-1", title: "Other desk" },
    ],
  });
  const html = render();
  expect(html).toContain("Check the sample");
  expect(html).not.toMatch(/Other desk|Private question/);
  fixture.errors.add("tasks.board");
  expect(render()).not.toContain("Check the sample");
});
