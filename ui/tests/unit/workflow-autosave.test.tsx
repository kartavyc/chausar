import { act, useEffect } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { WorkflowView } from "@/contracts";
import { EngineError, asError } from "@/engine/client";
import { connect } from "@/features/workflows/connections";
import { judge, listDrafts, readDraft, scopeOf } from "@/features/workflows/drafts";
import { type Def, defOf, remove } from "@/features/workflows/model";
import { useAgentEdits } from "@/features/workflows/use-agent-edits";
import { type Editing, useEditing } from "@/features/workflows/use-editing";

/** A definition whose one visible difference is the trigger's title. */
const def = (title: string): Def =>
  defOf({
    nodes: [{ id: "start", kind: "trigger", title, config: { on: "manual" }, position: { x: 0, y: 0 } }],
    edges: [],
  });
const titled = (title: string) => (d: Def) => ({ ...d, nodes: [{ ...d.nodes[0]!, title }] });
const titleOf = (d: Def) => d.nodes[0]?.title;

/** The engine's rules that matter here: revisions, and a note or publishing starts a version. */
class FakeEngine {
  def = def("Saved");
  revision = 1;
  history: { workflow_id: string; version: number; hash: string; by: string }[] = [];
  previous?: WorkflowView;
  canBrowse = true;
  versions: { def: Def; note?: string }[] = [{ def: this.def }];
  asked: string[] = [];
  /** Refuse saves with this code, or lose the answer after doing the work. */
  refuse: "unavailable" | "invalid_input" | null = null;
  errorData?: unknown;
  loseAnswer = false;
  beforeWrite?: () => Promise<void>;

  view = (): WorkflowView =>
    ({
      id: "wfl_one",
      workspace_id: workspace.id,
      version: this.versions.length,
      shown_version: this.versions.length,
      hands: this.history.length ? [{ who: "agent:test", part: "wrote", autonomy: "suggest" }] : [],
      revision: this.revision,
      hash: "h" + this.revision,
      definition: structuredClone(this.def),
      problems: [],
    }) as unknown as WorkflowView;

  write(next: Def, note?: string) {
    this.def = structuredClone(next);
    if (note || this.versions.at(-1)!.note) this.versions.push({ def: this.def, note });
    else this.versions[this.versions.length - 1] = { def: this.def };
    this.revision++;
  }

  call = async (op: string, input: Record<string, unknown>) => {
    this.asked.push(op);
    if (op === "workflows.get") return this.view();
    if (op === "workflows.restore") {
      const old = this.versions[(input.version as number) - 1]!;
      this.write(old.def, "Back to version " + input.version);
      return this.view();
    }
    if (op !== "workflows.save") throw new Error("Unexpected " + op);
    await this.beforeWrite?.();
    if (this.refuse)
      throw new EngineError({
        code: this.refuse,
        message: "The engine did not take it.",
        data: this.errorData,
      });
    if (input.revision !== this.revision)
      throw new EngineError({ code: "conflict", message: "Changed elsewhere." });
    this.write(input.definition as Def, input.note as string | undefined);
    if (this.loseAnswer) {
      this.loseAnswer = false;
      throw new EngineError({ code: "unavailable", message: "Connection lost." });
    }
    return this.view();
  };
}

let engine: FakeEngine;
const status = { state: "online" };
const call = (op: string, input: Record<string, unknown>) => engine.call(op, input);
const server = { id: "local", url: "http://127.0.0.1:12345" };
const workspace = { id: "" };
let nextWorkspace = 0;
const me = { data: { role: "owner" } };
vi.mock("@/engine", () => ({
  asError,
  useCall: () => call,
  useStatus: () => status,
  useCurrentServer: () => server,
  useWorkspace: () => workspace,
  useOp: (op: string) => {
    if (op === "workflows.versions") return { data: engine.history };
    if (op === "workflows.get") return { data: engine.previous };
    return me;
  },
}));

class Memory {
  items = new Map<string, string>();
  full = false;
  get length() {
    return this.items.size;
  }
  key(i: number) {
    return [...this.items.keys()][i] ?? null;
  }
  getItem(k: string) {
    return this.items.get(k) ?? null;
  }
  setItem(k: string, v: string) {
    if (this.full) throw new Error("QuotaExceededError");
    this.items.set(k, v);
  }
  removeItem(k: string) {
    this.items.delete(k);
  }
}

let storage: Memory;
const roots = new Set<ReturnType<typeof createRoot>>();
beforeEach(() => {
  vi.useFakeTimers();
  engine = new FakeEngine();
  workspace.id = "test-" + ++nextWorkspace;
  status.state = "online";
  me.data.role = "owner";
  storage = new Memory();
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  vi.stubGlobal("localStorage", storage);
  vi.stubGlobal("sessionStorage", storage);
  vi.stubGlobal("document", Object.assign(new EventTarget(), { hidden: false }));
  vi.stubGlobal("window", Object.assign(new EventTarget(), { HTMLIFrameElement: class {} }));
});
afterEach(async () => {
  await act(() => {
    for (const root of roots) root.unmount();
  });
  roots.clear();
  vi.unstubAllGlobals();
  vi.useRealTimers();
});

/** One editor screen, mounted on whatever the engine shows. */
async function open() {
  const host = Object.assign(new EventTarget(), { nodeType: 1, tagName: "DIV", ownerDocument: document });
  const root = createRoot(host as unknown as HTMLElement);
  roots.add(root);
  let view = engine.view();
  let editing: Editing;
  let edits: ReturnType<typeof useAgentEdits>;
  function Probe({ shown }: { shown: WorkflowView }) {
    const value = useEditing(shown);
    const marks = useAgentEdits(shown, value, engine.canBrowse);
    useEffect(() => {
      editing = value;
      edits = marks;
    });
    return null;
  }
  const render = () => act(() => root.render(<Probe shown={view} />));
  await render();
  return {
    get: () => editing,
    edits: () => edits,
    render,
    /** What the engine's events do: ask again and show the answer. */
    refresh: () => {
      view = engine.view();
      return render();
    },
    type: (title: string) => act(() => editing.change(titled(title))),
    wait: (ms = 400) => act(() => vi.advanceTimersByTimeAsync(ms)),
    close: () =>
      act(() => {
        roots.delete(root);
        root.unmount();
      }),
  };
}
const copies = () => [...storage.items.keys()].map((k) => readDraft(k)!);
const saves = () => engine.asked.filter((op) => op === "workflows.save").length;

describe("autosave", () => {
  it("waits for a pause, saves only the newest and keeps a copy until the engine has it", async () => {
    const screen = await open();
    await screen.type("A");
    await screen.wait(399);
    await screen.type("AB");
    await screen.wait(399);
    expect(saves()).toBe(0);
    expect(copies().map((c) => titleOf(c.def))).toEqual(["AB"]);
    await screen.wait(1);
    expect(saves()).toBe(1);
    expect(titleOf(engine.def)).toBe("AB");
    expect(screen.get().saving).toBe("saved");
    expect(copies()).toEqual([]);
    // Saving is all it does.
    expect(new Set(engine.asked)).toEqual(new Set(["workflows.save"]));
  });

  it("still waits 400 ms from the latest edit if a save was queued behind another write", async () => {
    const screen = await open();
    const pending = Promise.withResolvers<void>();
    engine.beforeWrite = () => pending.promise;
    await screen.type("In flight");
    await screen.wait();
    await screen.type("Queued");
    await screen.wait();
    await screen.type("Latest edit");
    engine.beforeWrite = undefined;
    await act(() => pending.resolve());

    await screen.wait(399);
    expect(saves()).toBe(1);
    expect(titleOf(engine.def)).toBe("In flight");
    expect(copies().map((c) => titleOf(c.def))).toEqual(["Latest edit"]);
    await screen.wait(1);
    expect(saves()).toBe(2);
    expect(titleOf(engine.def)).toBe("Latest edit");
    expect(copies()).toEqual([]);
  });

  it("saves a queued edit when the previous save committed but its answer was lost", async () => {
    const screen = await open();
    const pending = Promise.withResolvers<void>();
    engine.beforeWrite = () => pending.promise;
    engine.loseAnswer = true;
    await screen.type("First write");
    await screen.wait();
    await screen.type("Next write");
    await screen.wait();
    expect(saves()).toBe(1);
    await act(() => pending.resolve());
    expect(titleOf(engine.def)).toBe("Next write");
    expect(engine.revision).toBe(3);
    expect(screen.get().saving).toBe("saved");
    expect(copies()).toEqual([]);
  });

  it.each(["unavailable", "invalid_input"] as const)(
    "keeps work a save could not take (%s) and offers it after the screen is opened again",
    async (code) => {
      engine.refuse = code;
      const first = await open();
      await first.type("Unfinished");
      await first.wait();
      expect(first.get().saving).toBe("failed");
      await first.close();

      engine.refuse = null;
      const second = await open();
      // Nothing is applied unasked, and nothing was changed on the engine.
      expect(titleOf(second.get().def)).toBe("Saved");
      expect(titleOf(engine.def)).toBe("Saved");
      const [copy] = second.get().offered;
      expect(titleOf(copy!.def)).toBe("Unfinished");
      await act(async () => void (await second.get().bringBack(copy!.key)));
      await second.wait();
      expect(titleOf(second.get().def)).toBe("Unfinished");
      expect(titleOf(engine.def)).toBe("Unfinished");
      expect(second.get().offered).toEqual([]);
      expect(copies()).toEqual([]);
    },
  );

  it("can undo a change during a pending write without losing the undo on reload", async () => {
    const screen = await open();
    const pending = Promise.withResolvers<void>();
    engine.beforeWrite = () => pending.promise;
    await screen.type("In flight");
    await screen.wait();
    await act(() => screen.get().undo());
    expect(copies().map((c) => titleOf(c.def))).toEqual(["Saved"]);
    engine.beforeWrite = undefined;
    await act(() => pending.resolve());
    await screen.wait();
    expect(titleOf(engine.def)).toBe("Saved");
    expect(copies()).toEqual([]);
  });

  it("keeps a refused data connection recoverable and can save the repaired draft", async () => {
    const screen = await open();
    engine.refuse = "invalid_input";
    engine.errorData = {
      kind: "workflow_data_connection",
      node: "start",
      from: "start",
      port: "out",
      to: "finish",
      type: "image",
      reason: "source_data",
    };
    await screen.type("Refused");
    await screen.wait();
    expect(screen.get().dataConnection).toEqual({
      node: "start",
      from: "start",
      port: "out",
      to: "finish",
      type: "image",
      reason: "source_data",
    });
    expect(screen.get().saving).toBe("failed");
    expect(copies()[0]?.def.nodes[0]?.title).toBe("Refused");
    expect(copies()[0]?.sent).toBeUndefined();
    expect(engine.revision).toBe(1);

    engine.refuse = null;
    await screen.type("Repaired");
    await screen.wait();
    expect(screen.get().dataConnection).toBeUndefined();
    expect(screen.get().saving).toBe("saved");
    expect(titleOf(engine.def)).toBe("Repaired");
    expect(copies()).toEqual([]);
  });

  it("saves a repair that arrives before an older data connection refusal", async () => {
    const screen = await open();
    const pending = Promise.withResolvers<void>();
    engine.beforeWrite = () => pending.promise;
    engine.refuse = "invalid_input";
    engine.errorData = { kind: "workflow_data_connection", node: "start" };
    await screen.type("Refused");
    await screen.wait();

    await screen.type("Repaired while saving");
    await screen.wait();
    await act(async () => {
      engine.beforeWrite = undefined;
      pending.resolve();
      await Promise.resolve();
      engine.refuse = null;
    });
    expect(screen.get().dataConnection).toBeUndefined();
    expect(screen.get().saving).toBe("saved");
    expect(titleOf(engine.def)).toBe("Repaired while saving");
    expect(copies()).toEqual([]);
  });

  it("leaves an inline authorization value in memory and saves a vault reference by name", async () => {
    const screen = await open();
    const request = (config: Record<string, unknown>) => (d: Def) => ({
      ...d,
      nodes: [...d.nodes, { id: "http", kind: "http" as const, config }],
    });
    await act(() => screen.get().change(request({ headers: { Authorization: "example-inline-value" } })));
    await screen.wait();
    expect(saves()).toBe(0);
    expect(copies()).toEqual([]);
    expect(screen.get().credential).toBe(true);

    await act(() => screen.get().undo());
    await act(() => screen.get().change(request({ secrets: { Authorization: "Proof desk sign-in" } })));
    expect(copies()).toHaveLength(1);
    await screen.wait();
    expect(saves()).toBe(1);
    expect(screen.get().credential).toBe(false);
    expect(copies()).toEqual([]);
  });

  it("sends a save again after reconnecting and knows its own write when only the answer was lost", async () => {
    engine.loseAnswer = true;
    status.state = "online";
    const screen = await open();
    await screen.type("Arrived");
    await screen.wait();
    expect(screen.get().saving).toBe("failed");
    status.state = "connecting";
    await screen.render();
    status.state = "online";
    await screen.render();
    await screen.wait(0);
    expect(screen.get().saving).toBe("saved");
    expect(titleOf(engine.def)).toBe("Arrived");
    expect(copies()).toEqual([]);
  });

  it.each([false, true])(
    "gives newer edits their full pause after reconnecting (flushed: %s)",
    async (flush) => {
      engine.refuse = "unavailable";
      const screen = await open();
      await screen.type("While disconnected");
      await screen.wait();
      status.state = "connecting";
      await screen.render();
      await screen.type("Latest edit");
      if (flush) await act(async () => expect(await screen.get().flush()).toBe(false));
      await screen.wait(100);
      const before = saves();
      engine.refuse = null;
      status.state = "online";
      await screen.render();
      await screen.wait(299);
      expect(saves()).toBe(before);
      expect(titleOf(engine.def)).toBe("Saved");
      await screen.wait(1);
      expect(saves()).toBe(before + 1);
      expect(titleOf(engine.def)).toBe("Latest edit");
    },
  );

  it("keeps a lone condition branch from becoming an ordinary path when removing the condition", async () => {
    const graph = defOf({
      nodes: [
        ...def("Start").nodes,
        { id: "check", kind: "condition", config: { expression: "true" } },
        { id: "finish", kind: "end", config: { result: "Ready" } },
      ],
      edges: [{ from: "start", to: "check" }],
    });
    engine.write(graph);
    const screen = await open();
    const change = (f: (d: Def) => Def) => act(() => screen.get().change(f));
    await change((d) => connect(d, "start", "yes", "finish"));
    await change((d) => connect(d, "check", "yes", "finish", undefined, "text"));
    await screen.wait();
    expect(saves()).toBe(0);

    await change((d) => connect(d, "check", "yes", "finish"));
    await screen.wait();
    const joined = engine.def.edges;
    expect(joined).toEqual([...graph.edges, { from: "check", port: "yes", to: "finish" }]);
    await change((d) => remove(d, ["check"]));
    await screen.wait();
    expect(engine.def.edges).toEqual([]);
    await act(() => screen.get().undo());
    await screen.wait();
    expect(engine.def.edges).toEqual(joined);
    await act(() => screen.get().redo());
    await screen.wait();
    expect(engine.def.edges).toEqual([]);
  });
});

describe("agent saves in an open editor", () => {
  const entry = (by = "agent:test") => ({
    workflow_id: "wfl_one",
    version: engine.versions.length,
    hash: engine.view().hash,
    by,
  });

  it("waits for matching history, then follows new hashes in one version without writing", async () => {
    engine.history = [entry()];
    const screen = await open();
    expect(screen.edits()).toBeUndefined();
    engine.write(def("Renamed"));
    await screen.refresh();
    expect(screen.edits()).toBeUndefined();
    engine.history = [entry("owner")];
    await screen.render();
    expect(screen.edits()).toBeUndefined();
    engine.history = [entry()];
    await screen.render();
    expect(screen.edits()?.marks).toEqual(new Map([["start", "changed"]]));
    engine.write(defOf({ nodes: [...engine.def.nodes, { id: "end", title: "Finish", kind: "end" }] }));
    engine.history = [entry()];
    await screen.refresh();
    expect(screen.edits()?.marks).toEqual(new Map([["end", "added"]]));
    engine.write({ ...engine.def, edges: [{ from: "start", to: "end" }] });
    engine.history = [entry()];
    await screen.refresh();
    expect(Array.from(screen.edits()!.marks!.keys())).toEqual(["start", "end"]);
    engine.write(def("Renamed"));
    engine.history = [entry()];
    await screen.refresh();
    expect(screen.edits()?.message).toContain("An agent removed Finish.");
    expect(screen.edits()?.marks).toEqual(new Map([["start", "changed"]]));
    engine.canBrowse = false;
    await screen.render();
    expect(screen.edits()).toBeUndefined();
    expect(saves()).toBe(0);
  });

  it("never labels the owner's intervening save as the agent's edit", async () => {
    const screen = await open();
    engine.write(def("Owner"));
    const prior = entry("owner");
    const previous = engine.view();
    engine.write(defOf({ nodes: [...engine.def.nodes, { id: "end", kind: "end" }] }), "Agent");
    engine.history = [entry(), prior];
    await screen.refresh();
    expect(screen.edits()).toBeUndefined();
    engine.previous = { ...previous, hash: "stale" };
    await screen.render();
    expect(screen.edits()).toBeUndefined();
    engine.previous = previous;
    await screen.render();
    expect(screen.edits()?.marks).toEqual(new Map([["end", "added"]]));
  });

  it("reports the agent's save separately while the owner's draft stays on screen", async () => {
    const screen = await open();
    await screen.type("Mine");
    engine.write(def("Theirs"), "Agent");
    engine.history = [entry()];
    await screen.refresh();
    expect(screen.edits()?.message).toContain("Your draft is unchanged.");
    expect(screen.edits()?.marks).toBeUndefined();
    await screen.wait();
    expect(screen.get().saving).toBe("clash");
    expect(titleOf(screen.get().def)).toBe("Mine");
    expect(titleOf(engine.def)).toBe("Theirs");
    expect(screen.edits()?.marks).toBeUndefined();
    await act(() => screen.get().settle("theirs"));
    expect(screen.edits()?.marks?.get("start")).toBe("changed");
    await screen.type("A new draft");
    expect(screen.edits()).toBeUndefined();
  });
});

describe("somebody else changed it", () => {
  async function clashing() {
    const screen = await open();
    engine.write(def("Theirs"));
    await screen.type("Mine");
    await screen.wait();
    await screen.refresh();
    expect(screen.get().saving).toBe("clash");
    return screen;
  }

  it("sends nothing more until a person chooses, and keeping mine leaves theirs in the history", async () => {
    const screen = await clashing();
    const before = saves();
    await screen.type("Mine, more");
    await screen.wait(5000);
    expect(saves()).toBe(before);
    await act(async () => {
      expect(await screen.get().flush()).toBe(false);
    });
    expect(titleOf(engine.def)).toBe("Theirs");

    await act(() => screen.get().settle("mine"));
    expect(screen.get().saving).toBe("saved");
    expect(engine.versions.map((v) => titleOf(v.def))).toEqual(["Theirs", "Mine, more"]);
    expect(copies()).toEqual([]);
  });

  it("sets mine aside when theirs is taken, across a reload, and asks again when brought back", async () => {
    const screen = await clashing();
    await act(() => screen.get().settle("theirs"));
    await screen.refresh();
    expect(titleOf(screen.get().def)).toBe("Theirs");
    expect(screen.get().offered.map((c) => titleOf(c.def))).toEqual(["Mine"]);
    await screen.close();

    const again = await open();
    const [copy] = again.get().offered;
    await act(async () => void (await again.get().bringBack(copy!.key)));
    await again.wait(5000);
    expect(again.get().saving).toBe("clash");
    expect(titleOf(again.get().def)).toBe("Mine");
    expect(titleOf(engine.def)).toBe("Theirs");
    await act(() => again.get().settle("mine"));
    expect(engine.versions.map((v) => titleOf(v.def))).toEqual(["Theirs", "Mine"]);
  });

  it("keeps both versions on screen when storage fills up during Take theirs", async () => {
    const screen = await clashing();
    storage.full = true;
    await act(async () => {
      expect(await screen.get().settle("theirs")).toBe(false);
    });
    expect(screen.get().saving).toBe("clash");
    expect(titleOf(screen.get().def)).toBe("Mine");
    expect(titleOf(engine.def)).toBe("Theirs");
  });

  it("shows another writer's newest edit before allowing Keep mine", async () => {
    const screen = await clashing();
    engine.write(def("Changed again"));
    const before = saves();
    await act(async () => {
      expect(await screen.get().settle("mine")).toBe(false);
    });
    expect(saves()).toBe(before);
    expect(titleOf(screen.get().saved)).toBe("Changed again");
    await act(async () => {
      expect(await screen.get().settle("mine")).toBe(true);
    });
    expect(engine.versions.map((v) => titleOf(v.def))).toEqual(["Changed again", "Mine"]);
  });

  it("keeps the draft on screen when Take theirs would choose an unreviewed version", async () => {
    const screen = await clashing();
    engine.write(def("Changed again"));
    await act(async () => {
      expect(await screen.get().settle("theirs")).toBe(false);
    });
    expect(screen.get().saving).toBe("clash");
    expect(titleOf(screen.get().saved)).toBe("Changed again");
    expect(titleOf(screen.get().def)).toBe("Mine");
    expect(screen.get().offered).toEqual([]);

    await act(() => screen.get().settle("theirs"));
    expect(titleOf(screen.get().def)).toBe("Changed again");
    expect(screen.get().offered.map((copy) => titleOf(copy.def))).toEqual(["Mine"]);
  });

  it("keeps the choice open when the screen is left without making one", async () => {
    const screen = await clashing();
    await screen.close();
    expect(titleOf(engine.def)).toBe("Theirs");
    const again = await open();
    expect(again.get().offered.map((c) => titleOf(c.def))).toEqual(["Mine"]);
  });

  it("puts the undo in its own version after somebody else saved", async () => {
    const screen = await open();
    await screen.type("Mine");
    await screen.wait();
    engine.write(def("Theirs"));
    await screen.refresh();
    expect(titleOf(screen.get().def)).toBe("Theirs");
    await act(() => screen.get().undo());
    await screen.wait();
    expect(titleOf(engine.def)).toBe("Mine");
    expect(engine.versions.map((v) => titleOf(v.def))).toEqual(["Theirs", "Mine"]);
  });

  it("keeps an incoming version even when it arrived before the first local edit", async () => {
    const screen = await open();
    engine.write(def("Theirs"));
    await screen.refresh();
    await screen.type("My edit of theirs");
    await screen.wait();
    expect(engine.versions.map((v) => titleOf(v.def))).toEqual(["Theirs", "My edit of theirs"]);
  });
});

describe("going back to a version", () => {
  it.each(["workspace", "role", "disconnect", "close"])(
    "drops a pending restore when the review ends during autosave (%s)",
    async (change) => {
      engine.write(def("Second"), "Named");
      const screen = await open();
      await screen.type("Pending draft");
      const pending = Promise.withResolvers<void>();
      engine.beforeWrite = () => pending.promise;
      let restoring!: Promise<boolean>;
      await act(() => {
        restoring = screen.get().restore(1, { hash: "reviewed", draft: screen.get().def });
      });
      expect(saves()).toBe(1);
      if (change === "workspace") workspace.id = "another-workspace";
      if (change === "role") me.data.role = "viewer";
      if (change === "disconnect") status.state = "connecting";
      if (change === "close") await screen.close();
      else await screen.render();
      await act(async () => {
        pending.resolve();
        expect(await restoring).toBe(false);
      });
      expect(engine.asked).not.toContain("workflows.restore");
      expect(titleOf(engine.def)).toBe("Pending draft");
    },
  );

  it("sends the reviewed hash with the flushed revision and requires a fresh review after a race", async () => {
    engine.write(def("Second"), "Named");
    const screen = await open();
    await screen.type("Pending draft");
    const review = { hash: "reviewed-version-1", draft: screen.get().def };
    const callEngine = engine.call;
    const written: Record<string, unknown>[] = [];
    vi.spyOn(engine, "call").mockImplementation(async (op, input) => {
      if (op !== "workflows.restore") return callEngine(op, input);
      written.push(input);
      engine.write(def("Elsewhere while restoring"), "Remote");
      throw new EngineError({ code: "conflict", message: "The reviewed workflow changed." });
    });
    await act(async () => {
      await expect(screen.get().restore(1, review)).rejects.toMatchObject({ code: "conflict" });
    });
    expect(written).toEqual([{ id: "wfl_one", version: 1, revision: 3, hash: review.hash }]);
    expect(titleOf(screen.get().def)).toBe("Elsewhere while restoring");
    expect(engine.versions.map((v) => titleOf(v.def))).toEqual([
      "Saved",
      "Second",
      "Pending draft",
      "Elsewhere while restoring",
    ]);
    await act(async () => {
      expect(await screen.get().restore(1, review)).toBe(false);
    });
    expect(written).toHaveLength(1);
  });

  it("reports a stale restore even when the latest draft cannot be loaded", async () => {
    engine.write(def("Second"), "Named");
    const screen = await open();
    const review = { hash: "reviewed-version-1", draft: screen.get().def };
    const conflict = new EngineError({ code: "conflict", message: "The reviewed workflow changed." });
    const callEngine = engine.call;
    let raced = false;
    vi.spyOn(engine, "call").mockImplementation(async (op, input) => {
      if (op === "workflows.restore") {
        raced = true;
        engine.write(def("Edited elsewhere"), "Remote");
        throw conflict;
      }
      if (op === "workflows.get" && raced) {
        throw new EngineError({ code: "unavailable", message: "Connection lost." });
      }
      return callEngine(op, input);
    });
    await act(async () => {
      await expect(screen.get().restore(1, review)).rejects.toBe(conflict);
    });
    expect(screen.get().def).toBe(review.draft);
    expect(titleOf(engine.def)).toBe("Edited elsewhere");
    expect(saves()).toBe(0);
  });

  it("saves what is on screen first, and undo returns to it", async () => {
    engine.write(def("Second"), "Named");
    const screen = await open();
    await screen.type("Not saved yet");
    await act(async () => void (await screen.get().restore(1)));
    await screen.wait(5000);
    expect(engine.asked.filter((op) => op !== "workflows.get")).toEqual([
      "workflows.save",
      "workflows.restore",
    ]);
    expect(engine.versions.map((v) => titleOf(v.def))).toEqual(["Saved", "Second", "Not saved yet", "Saved"]);
    expect(titleOf(screen.get().def)).toBe("Saved");
    await act(() => screen.get().undo());
    expect(titleOf(screen.get().def)).toBe("Not saved yet");
  });

  it("does not go back while the changes on screen cannot be saved", async () => {
    engine.refuse = "invalid_input";
    const screen = await open();
    await screen.type("Kept here");
    await act(async () => {
      expect(await screen.get().restore(1)).toBe(false);
    });
    expect(engine.asked).not.toContain("workflows.restore");
    expect(titleOf(screen.get().def)).toBe("Kept here");
  });
});

describe("the copy on this device", () => {
  it("says so when it cannot be written, and still saves", async () => {
    storage.full = true;
    engine.refuse = "invalid_input";
    const screen = await open();
    await screen.type("Too big");
    await screen.wait();
    expect(screen.get().stored).toBe(false);
    engine.refuse = null;
    await act(() => screen.get().flush());
    expect(screen.get().stored).toBe(true);
    expect(titleOf(engine.def)).toBe("Too big");
  });

  it("can recover a refused edit after navigating within a window with full storage", async () => {
    storage.full = true;
    engine.refuse = "invalid_input";
    const screen = await open();
    await screen.type("Kept in this window");
    await screen.wait();
    await screen.close();
    const reopened = await open();
    const copy = reopened.get().offered.find((draft) => titleOf(draft.def) === "Kept in this window");
    expect(copy?.volatile).toBe(true);
    engine.refuse = null;
    storage.full = false;
    await act(async () => {
      expect(await reopened.get().bringBack(copy!.key)).toBe(true);
    });
    await reopened.wait();
    expect(titleOf(engine.def)).toBe("Kept in this window");
  });

  it("belongs to one login and one workflow, and unreadable entries are left alone", () => {
    const mine = scopeOf("local", "ws", "owner", "wfl_one");
    const kept = { at: 1, base: { revision: 1, def: def("Saved") }, def: def("Changed") };
    storage.setItem(mine + "a", JSON.stringify(kept));
    storage.setItem(scopeOf("local", "ws", "phone", "wfl_one") + "b", JSON.stringify(kept));
    storage.setItem(scopeOf("local", "ws", "owner", "wfl_one_two") + "c", JSON.stringify(kept));
    storage.setItem(mine + "damaged", "{");
    storage.setItem(mine + "odd", JSON.stringify({ ...kept, def: { nodes: [null], edges: [] } }));
    expect(listDrafts(mine, mine + "current").map((c) => c.key)).toEqual([mine + "a"]);
    expect(storage.items.size).toBe(5);
  });

  it("is judged by what the engine has now", () => {
    const kept = {
      at: 1,
      base: { revision: 1, def: def("Base") },
      sent: { def: def("Sent"), revision: 2 },
      def: def("Newest"),
    };
    expect(judge(kept, { def: def("Newest"), revision: 3 })).toBe("same");
    expect(judge(kept, { def: def("Base"), revision: 1 })).toBe("ahead");
    expect(judge(kept, { def: def("Sent"), revision: 2 })).toBe("ahead");
    expect(judge(kept, { def: def("Somebody else"), revision: 2 })).toBe("clash");
    expect(judge(kept, { def: def("Sent"), revision: 3 })).toBe("clash");
  });
});
