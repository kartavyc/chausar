import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { Dashboard, RoutineRow } from "@/contracts";
import { PageRoutines } from "@/features/dashboards/page-routine";
import { Document, dispatch, type Element } from "./fake-dom";

type Handlers = { onError?: (e: unknown) => void };
const { world } = vi.hoisted(() => ({
  world: {
    owner: true as boolean | undefined,
    has: true,
    answers: new Map<string, unknown>(),
    sent: [] as [string, Record<string, unknown>][],
    /** What the engine says to the next call: an error code, or nothing for a yes. */
    fails: [] as string[],
    refetch: vi.fn(),
    toast: vi.fn(),
    choose: undefined as unknown as (v: string) => void,
  },
}));

vi.mock("@/engine", async () => {
  const { useState } = await import("react");
  return {
    useHas: () => world.has,
    useWorkspace: () => ({ id: "ws" }),
    useOp: (op: string, _: unknown, opts: { enabled?: boolean } = {}) => ({
      data: opts.enabled === false ? undefined : world.answers.get(op),
      refetch: world.refetch,
    }),
    useAction: (op: string, opts: { onSuccess?: (v: unknown) => void } = {}) => {
      const [error, fail] = useState<{ code: string } | null>(null);
      return {
        error,
        isPending: false,
        mutate: (input: Record<string, unknown>, on: Handlers = {}) => {
          world.sent.push([op, input]);
          const code = world.fails.shift();
          fail(code ? { code } : null);
          if (code) on.onError?.({ code });
          else opts.onSuccess?.({});
        },
      };
    },
  };
});
vi.mock("@/shell/role", () => ({ useOwner: () => world.owner }));
vi.mock("@/shell/router", () => ({
  Link: ({ children, to }: { children: React.ReactNode; to: string }) => (
    <p>
      {children} {to}
    </p>
  ),
}));
vi.mock("@/features/routines/mcp-event", () => ({
  eventWatch: (check?: { mcp_event?: unknown } | null) => check?.mcp_event,
}));
vi.mock("@/features/workflows/read-first", () => ({
  Reads: ({ lines }: { lines: string[] }) => <p>{lines.join(" ")}</p>,
}));
vi.mock("@/kit", () => {
  type Any = Record<string, never> & { children?: React.ReactNode };
  const Box = ({ children }: Any) => <div>{children}</div>;
  return {
    toast: world.toast,
    Button: ({ children, onClick, disabled, busy }: Any) => (
      <button disabled={!!(disabled || busy)} onClick={onClick}>
        {children}
      </button>
    ),
    Dialog: ({ title, about, children, actions }: Any) => (
      <div>
        <h1>{title}</h1>
        <p>{about}</p>
        {children}
        {actions}
      </div>
    ),
    Row: ({ title, sub, actions }: Any) => (
      <li>
        {title} {sub} {actions}
      </li>
    ),
    Select: ({ onChange, options }: { onChange: (v: string) => void; options: { label: string }[] }) => {
      world.choose = onChange;
      return <p>{"Choices: " + options.map((o) => o.label).join(", ")}</p>;
    },
    List: Box,
    Field: Box,
    ErrorNote: ({ error }: { error: { code: string } }) => <p>{"Error " + error.code}</p>,
  };
});

const board = {
  id: "dsh",
  title: "Week",
  version: 3,
  published: false,
  created_by: "agent:agt",
  created_at: 1,
  updated_at: 1,
  pages: [{ id: "plan", title: "Plan", widgets: [] }],
} satisfies Dashboard;
const routine = (id: string, title: string, over: Record<string, unknown> = {}) =>
  ({
    id,
    title,
    state: "active",
    revision: "rev-" + id,
    reads: ["Every hour.", "It counts " + title],
    do: { prompt: "Count", agent_id: "agt", conversation_id: "cnv" },
    ...over,
  }) as unknown as RoutineRow;
const loaves = routine("r1", "Loaves");
const page = (routines: unknown[], origin: unknown = { agent_id: "agt", conversation_id: "cnv" }) => [
  { page: "plan", origin, routines },
];
const approved = { routine_id: "r1", version: 3, current: true };
const seen = { dashboard_id: "dsh", page: "plan", version: 3, routine_id: "r1", expected: "rev-r1" };

let host: Element;
let root: Root;
const render = (d: Dashboard = board) => act(async () => root.render(<PageRoutines d={d} page="plan" />));
const button = (name: string) =>
  host.find((e) => e.tagName === "BUTTON" && e.textContent === name)[0] as Element | undefined;
const click = async (name: string) => {
  const found = button(name);
  if (!found) throw new Error(`No button ${name} in ${host.textContent}`);
  await act(async () => void dispatch(host, found, "click"));
};

beforeEach(() => {
  const doc = new Document();
  vi.stubGlobal("document", doc);
  vi.stubGlobal("window", Object.assign(new EventTarget(), { document: doc, HTMLIFrameElement: class {} }));
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  host = doc.createElement("div");
  doc.body.appendChild(host);
  root = createRoot(host as never);
  Object.assign(world, { owner: true, has: true, sent: [], fails: [] });
  world.toast.mockReset();
  world.refetch.mockReset();
  world.answers = new Map<string, unknown>([
    ["dashboards.page_routines", page([approved])],
    ["routines.list", [loaves]],
  ]);
});
afterEach(async () => {
  await act(async () => root.unmount());
  vi.unstubAllGlobals();
});

it("reads the routine back and starts it for the page that is on screen", async () => {
  await render();
  await click("Loaves");
  expect(host.textContent).toContain("Run “Loaves” now?");
  expect(host.textContent).toContain("It counts Loaves");
  expect(world.sent).toEqual([]);
  await click("Run now");
  expect(world.sent).toEqual([["routines.run_from_page", { ...seen, key: expect.any(String) }]]);
  expect(world.toast).toHaveBeenCalledWith("Routine started");
  expect(button("Run now")).toBeUndefined();
});

it("sends the same press again after a lost answer, even once the page changed", async () => {
  world.fails = ["uncertain", "uncertain"];
  await render();
  await click("Loaves");
  await click("Run now");
  expect(host.textContent).toContain("Could not confirm that it started");
  await click("Try again");
  await click("Not now");

  // Closed and opened again, with another version by now: still a question about that press.
  world.answers.set("dashboards.page_routines", page([{ ...approved, current: false }]));
  await render({ ...board, version: 4 });
  await click("Loaves");
  await click("Try again");
  expect(world.sent).toHaveLength(3);
  expect(world.sent[1]).toEqual(world.sent[0]);
  expect(world.sent[2]).toEqual(world.sent[0]);
  // Answered now, so the next press would need a new look.
  expect(button("Loaves")).toBeUndefined();
  expect(button("Check “Loaves” again")).toBeDefined();
});

it("uses a new key for a new press", async () => {
  await render();
  for (let i = 0; i < 2; i++) {
    await click("Loaves");
    await click("Run now");
  }
  expect(world.sent[0]![1].key).not.toBe(world.sent[1]![1].key);
});

it("does not send what changed while it was being read", async () => {
  await render();
  await click("Loaves");
  await render({ ...board, version: 4 });
  expect(host.textContent).toContain("The page or the routine changed.");
  await click("Run now");
  expect(world.sent).toEqual([]);
  await render();
  world.answers.set("routines.list", [{ ...loaves, revision: "other" }]);
  await render();
  await click("Run now");
  expect(world.sent).toEqual([]);
});

it("does not repeat a press the engine refused", async () => {
  world.fails = ["conflict"];
  await render();
  await click("Loaves");
  await click("Run now");
  expect(host.textContent).toContain("Error conflict");
  await click("Run now");
  expect(world.sent).toHaveLength(1);
});

it("offers only routines of that agent and chat, and approves what was read", async () => {
  const other = (over: object) => ({ prompt: "Count", agent_id: "agt", conversation_id: "cnv", ...over });
  world.answers.set("dashboards.page_routines", page([]));
  world.answers.set("routines.list", [
    loaves,
    routine("r2", "Rolls", { do: other({ agent_id: null }) }),
    routine("r3", "Elsewhere", { do: other({ conversation_id: "cnv2" }) }),
    routine("r4", "Own thread", { do: other({ conversation_id: null }) }),
    routine("r5", "Helper", { do: other({ agent_id: "agt2" }) }),
    routine("r6", "Gone", { state: "removed" }),
    routine("r7", "Event", { check: { mcp_event: { name: "sale" } } }),
    routine("r8", "Operation", { do: { op: "dashboards.list", input: {} } }),
  ]);
  await render();
  await click("Add a routine");
  expect(host.textContent).toContain("Choices: Loaves, Rolls");
  await act(async () => world.choose("r2"));
  expect(host.textContent).toContain("It counts Rolls");
  await click("Add to version 3");
  expect(world.sent).toEqual([["routines.put_on_page", { ...seen, routine_id: "r2", expected: "rev-r2" }]]);
  expect(world.refetch).toHaveBeenCalled();
});

it("does not approve a routine that changed while it was being read", async () => {
  world.answers.set("dashboards.page_routines", page([]));
  await render();
  await click("Add a routine");
  world.answers.set("routines.list", [{ ...loaves, revision: "other", reads: ["Something else"] }]);
  await render();
  expect(host.textContent).toContain("This routine changed.");
  await click("Add to version 3");
  expect(world.sent).toEqual([]);
});

it("asks for a new look on a new version, and can take a routine off", async () => {
  world.answers.set("dashboards.page_routines", page([{ ...approved, version: 2, current: false }]));
  await render();
  expect(button("Loaves")).toBeUndefined();
  await click("Check “Loaves” again");
  expect(host.textContent).toContain("Added to version 2.");
  await click("Take off");
  expect(world.sent).toEqual([
    ["dashboards.page_routine_remove", { id: "dsh", page: "plan", routine_id: "r1" }],
  ]);
});

it("shows nothing to a teammate, on an older engine, or on a page no chat made", async () => {
  world.owner = false;
  await render();
  expect(host.textContent).toBe("");
  Object.assign(world, { owner: true, has: false });
  await render();
  expect(host.textContent).toBe("");
  world.has = true;
  world.answers.set("dashboards.page_routines", []);
  await render();
  expect(host.textContent).toBe("");
});
