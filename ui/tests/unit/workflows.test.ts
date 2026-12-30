import { describe, expect, it } from "vitest";
import type { PaletteTool } from "@/contracts";
import { findTools } from "@/features/workflows/add-step";
import {
  type Def,
  type Line,
  addStep,
  canConnect,
  configure,
  copy,
  outline,
  paste,
  remove,
} from "@/features/workflows/model";
import { partsOf, scheduleOf } from "@/features/workflows/schedule";
import { detail, needsYou, plain, runState, stepState } from "@/features/workflows/words";

const lines = (text: string) =>
  text.split(",").map((l) => {
    const [from = "", to = ""] = l.trim().split(">");
    const [id = "", port] = from.split(".");
    return { from: id, to, ...(port ? { port } : {}) };
  });
const def = (kinds: Record<string, string>, edges: string): Def =>
  ({
    nodes: Object.entries(kinds).map(([id, kind], i) => ({
      id,
      kind,
      title: id,
      config:
        kind === "human"
          ? {
              question: "?",
              choices: [
                { id: "a", label: "A" },
                { id: "b", label: "B" },
              ],
            }
          : {},
      position: { x: i * 10, y: 0 },
    })),
    edges: lines(edges),
    settings: {},
  }) as unknown as Def;

/** The list view as text: steps by name, `[way: ...]` for a branch, `^step` for going on elsewhere. */
const told = (l: Line[]): string =>
  l
    .map((x) => {
      if (x.is === "step") return x.step.id;
      if (x.is === "branch") return `[${x.port.id}: ${told(x.lines)}]`;
      return x.is === "onward" ? `^${x.to.id}` : "+";
    })
    .join(" ");

describe("the list view of a workflow", () => {
  it("puts a step after a branch only when every way comes through it", () => {
    const d = def(
      { start: "trigger", big: "condition", ask: "human", call: "tool", keep: "tool", done: "end" },
      "start>big, big.yes>ask, big.no>keep, ask.a>call, ask.b>keep, call>done, keep>done",
    );
    const text = told(outline(d));
    // "No" goes to "keep", which the first way need not pass, so "done" is where they meet.
    expect(text).toBe("start big [yes: ask [a: call] [b: keep] [out: +]] [no: ^keep] done");
  });
  it("says straight on when a way skips to the meeting step", () => {
    const d = def(
      { start: "trigger", big: "condition", call: "tool", done: "end" },
      "start>big, big.yes>call, big.no>done, call>done",
    );
    expect(told(outline(d))).toBe("start big [yes: call] [no: ] done");
  });
  it("shows every step once, whatever the shape", () => {
    const d = def(
      { start: "trigger", list: "each", page: "http", count: "transform", a: "tool", b: "tool", done: "end" },
      "start>list, list.item>page, list.done>count, count>a, count>b, a>done, b>done",
    );
    const text = told(outline(d));
    for (const n of d.nodes)
      expect(text.match(new RegExp(`(^|[^^a-z])${n.id}\\b`, "g")), n.id).toHaveLength(1);
  });
});

describe("editing steps", () => {
  const d = def({ start: "trigger", one: "tool", two: "tool" }, "start>one, one>two");
  it("puts a new step on a line without losing the line", () => {
    const x = addStep(d, { kind: "wait", title: "Pause", config: {} }, { on: { from: "one", to: "two" } });
    expect(x.def.edges.map((e) => `${e.from}>${e.to}`).toSorted()).toEqual(
      ["start>one", `one>${x.id}`, `${x.id}>two`].toSorted(),
    );
  });
  it("closes the gap when a step is removed", () => {
    expect(remove(d, ["one"]).edges).toMatchObject([{ from: "start", to: "two" }]);
  });
  it("never lets a path lead back to itself or into the start", () => {
    expect(canConnect(d, "two", "one", "out")).toBe(false);
    expect(canConnect(d, "one", "one", "out")).toBe(false);
    expect(canConnect(d, "two", "start", "out")).toBe(false);
  });
  it("pastes several steps below, with their values pointing at the copies", () => {
    const with_value: Def = {
      ...d,
      nodes: d.nodes.map((n) =>
        n.id === "two" ? { ...n, config: { tool: "x.y", input: { to: "{{ nodes.one.output.id }}" } } } : n,
      ) as Def["nodes"],
    };
    const x = paste(with_value, copy(with_value, ["one", "two"]));
    const [one, two] = x.ids.map((id) => x.def.nodes.find((n) => n.id === id));
    expect(two?.config).toMatchObject({ input: { to: `{{ nodes.${one?.id}.output.id }}` } });
    expect(Math.min(one?.position?.y ?? 0, two?.position?.y ?? 0)).toBeGreaterThan(100);
  });
});

describe("words", () => {
  it("shows signed amounts in their own currency without hiding unrelated fields", () => {
    expect(plain({ minor: 1, currency: "USD" })).toMatch(/0\.01 USD$/);
    expect(plain({ minor: -123, currency: "INR" })).toMatch(/-.*1\.23 INR$/);
    expect(plain({ minor: 0, currency: "JPY" })).toMatch(/0 JPY$/);
    expect(plain({ minor: 30, currency: "USD", balance: 5 })).toContain("Balance");
    expect(plain({ minor: 0.5, currency: "INR" })).not.toContain("INR");
  });
  it("counts a waiting agent as needing the person only when it does", () => {
    expect(needsYou({ kind: "agent" })).toBe(false);
    expect(needsYou({ kind: "agent", asks: "Codex is signed out." })).toBe(true);
    expect(stepState({ state: "waiting", wait: { kind: "agent", asks: "Codex is signed out." } }).tone).toBe(
      "needs",
    );
    expect(runState({ state: "waiting", waits: [] })).toBe("waiting");
    const wait = { step_id: "s", node_id: "n", key: "k", because: "" };
    expect(runState({ state: "waiting", waits: [{ ...wait, kind: "agent" }] })).toBe("running");
    expect(runState({ state: "waiting", waits: [{ ...wait, kind: "time" }] })).toBe("waiting");
    const held = { ...wait, kind: "agent" as const, until: 12345, reset_at: 12345 };
    expect(runState({ state: "waiting", waits: [held] })).toBe("waiting");
    expect(stepState({ state: "waiting", wait: held }).tone).toBe("quiet");
    expect(needsYou(held)).toBe(false);
  });
  it("finds tools by what they are called before what they say", () => {
    const tool = (name: string, title: string, about = ""): PaletteTool =>
      ({ name, title, about, area: name.split(".")[0] }) as unknown as PaletteTool;
    const all = [
      tool("inbox.send", "Send a message", "Uses a task."),
      tool("tasks.create", "Create a task"),
      tool("tasks.list", "List tasks"),
    ];
    expect(findTools(all, "task").map((x) => x.name)).toEqual(["tasks.create", "tasks.list", "inbox.send"]);
    expect(findTools(all, "create invoice")).toEqual([]);
  });
});

describe("schedules", () => {
  it("at a time of day come back as they were put in", () => {
    for (const s of [
      { cron: "0 9 * * *" },
      { cron: "30 8 * * 1-5" },
      { cron: "0 10 * * 1,3" },
      { cron: "0 10 1 * *" },
    ])
      expect(scheduleOf(partsOf(s)), JSON.stringify(s)).toMatchObject(s);
  });
});

it("keeps a folder requirement through a mailbox change until the owner chooses again", () => {
  const initial = configure(def({ start: "trigger" }, ""), "start", {
    on: "message",
    mailbox: { connection_id: "first", account_id: "desk" },
    folder_id: "Label_7",
    sender: "@shop.test",
  });
  expect(detail(initial.nodes[0]!, initial)).toContain("Label_7");
  for (const mailbox of [undefined, { connection_id: "first", account_id: "replacement" }]) {
    const changed = configure(initial, "start", { mailbox });
    expect(changed.nodes[0]!.config).toMatchObject({ folder_id: "", sender: "@shop.test" });
    expect(detail(changed.nodes[0]!, changed)).toContain("Choose a folder or label");
    const cleared = configure(changed, "start", { folder_id: undefined });
    expect(cleared.nodes[0]!.config).not.toHaveProperty("folder_id");
  }
});
