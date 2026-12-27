/**
 * The copy being edited: kept on screen at once, with undo, and saved by itself a moment later.
 * The engine keeps versions, so nothing here needs a save button.
 */
import { useCallback, useEffect, useRef, useState } from "react";
import type { WorkflowProblem, WorkflowView } from "@/contracts";
import { said } from "@/i18n/said";
import { type EngineError, useCall } from "@/engine";
import { type Def, defOf, sameDef } from "./model";

type History = { past: Def[]; now: Def; future: Def[]; merge: string | null; at: number };
const DEPTH = 200;
const PAUSE = 600;
/** Typing in one field within this time is one step back. */
const SITTING = 1500;

export type Saving = "saved" | "saving" | "unsaved" | "clash" | "failed";
export type Editing = {
  def: Def;
  /** `merge` joins quick changes to the same thing into one step back. */
  change: (f: (d: Def) => Def, merge?: string) => void;
  undo: () => void;
  redo: () => void;
  canUndo: boolean;
  canRedo: boolean;
  saving: Saving;
  error: EngineError | null;
  problems: WorkflowProblem[];
  /** Save now and wait for it, before running or publishing. */
  flush: () => Promise<boolean>;
  /** The fingerprint of what was saved last, so that this and nothing newer goes live. */
  hash: () => string;
  /** After a clash: keep what is here, or take what the other person saved. */
  settle: (keep: "mine" | "theirs") => void;
};

export function useEditing(view: WorkflowView): Editing {
  const call = useCall();
  const [h, setH] = useState<History>(() => ({
    past: [],
    now: defOf(view.definition),
    future: [],
    merge: null,
    at: 0,
  }));
  const [saving, setSaving] = useState<Saving>("saved");
  const [error, setError] = useState<EngineError | null>(null);
  const [problems, setProblems] = useState(view.problems);
  const now = useRef(h.now);
  const kept = useRef({ def: h.now, revision: view.revision, hash: view.hash });
  const going = useRef<Promise<boolean> | null>(null);
  const latest = useRef(view);
  const timer = useRef<ReturnType<typeof setTimeout>>(undefined);
  const id = view.id;

  /** Someone else, an agent perhaps, saved a newer one and nothing here is unsaved: show it. */
  const adopt = useCallback((v: WorkflowView) => {
    if (v.revision < kept.current.revision) return;
    setProblems(v.problems);
    if (v.revision === kept.current.revision) return;
    const def = defOf(v.definition);
    if (sameDef(def, now.current)) {
      kept.current = { def: now.current, revision: v.revision, hash: v.hash };
      return;
    }
    kept.current = { def, revision: v.revision, hash: v.hash };
    now.current = def;
    setH((x) => ({ past: [...x.past, x.now].slice(-DEPTH), now: def, future: [], merge: null, at: 0 }));
  }, []);

  const save = useCallback(async (): Promise<boolean> => {
    clearTimeout(timer.current);
    // Several flushes may be waiting on the same request. Only one may send next.
    while (going.current) if (!(await going.current)) return false;
    const def = now.current;
    if (def === kept.current.def) return true;
    setSaving("saving");
    const send = () => call("workflows.save", { id, definition: def, revision: kept.current.revision });
    const run = send()
      .catch(async (e: EngineError) => {
        // Going live or a new name also counts as a change. Only a changed workflow is a clash.
        if (e.code !== "conflict") throw e;
        const v = await call("workflows.get", { id });
        if (!sameDef(defOf(v.definition), kept.current.def)) throw e;
        kept.current.revision = v.revision;
        return send();
      })
      .then((w) => {
        kept.current = { def, revision: w.revision, hash: w.hash };
        setProblems(w.problems);
        setError(null);
        setSaving(now.current === def ? "saved" : "unsaved");
        return true;
      })
      .catch((e: EngineError) => {
        setError(e);
        setSaving(e.code === "conflict" ? "clash" : "failed");
        return false;
      })
      .finally(() => {
        going.current = null;
      });
    going.current = run;
    return run;
  }, [call, id]);

  useEffect(() => {
    latest.current = view;
    if (!going.current && now.current === kept.current.def) adopt(view);
  }, [view, adopt, saving]);

  useEffect(() => {
    now.current = h.now;
    // Undo can return to the last saved definition while another definition is on
    // its way to the engine. Save the undo after that write has finished.
    if (h.now === kept.current.def && !going.current) {
      setSaving((s) => (s === "unsaved" ? "saved" : s));
      return;
    }
    setSaving((s) => (s === "clash" ? s : "unsaved"));
    timer.current = setTimeout(() => void save(), PAUSE);
    return () => clearTimeout(timer.current);
  }, [h.now, save]);

  // Leaving the screen must not lose the last change.
  useEffect(
    () => () => {
      if (going.current || now.current !== kept.current.def) void save();
    },
    [save],
  );

  const change = useCallback((f: (d: Def) => Def, merge: string | null = null) => {
    const t = Date.now();
    setH((x) => {
      const next = f(x.now);
      if (next === x.now) return x;
      const joined = merge !== null && merge === x.merge && t - x.at < SITTING;
      return {
        past: joined ? x.past : [...x.past, x.now].slice(-DEPTH),
        now: next,
        future: [],
        merge,
        at: t,
      };
    });
  }, []);
  const undo = useCallback(
    () =>
      setH((x) => {
        const last = x.past.at(-1);
        return last
          ? { past: x.past.slice(0, -1), now: last, future: [x.now, ...x.future], merge: null, at: 0 }
          : x;
      }),
    [],
  );
  const redo = useCallback(
    () =>
      setH((x) => {
        const [next, ...future] = x.future;
        return next ? { past: [...x.past, x.now], now: next, future, merge: null, at: 0 } : x;
      }),
    [],
  );
  const flush = useCallback(async () => {
    for (let n = 0; n < 4 && (going.current || now.current !== kept.current.def); n++)
      if (!(await save())) return false;
    return !going.current && now.current === kept.current.def;
  }, [save]);
  const hash = useCallback(() => kept.current.hash, []);
  const settle = useCallback(
    (keep: "mine" | "theirs") => {
      setError(null);
      const v = latest.current;
      const theirs = { def: defOf(v.definition), revision: v.revision, hash: v.hash };
      if (keep === "theirs") {
        kept.current = theirs;
        now.current = theirs.def;
        setProblems(v.problems);
        setH((x) => ({
          past: [...x.past, x.now].slice(-DEPTH),
          now: theirs.def,
          future: [],
          merge: null,
          at: 0,
        }));
        setSaving("saved");
        return;
      }
      kept.current = theirs;
      setSaving("unsaved");
      void save();
    },
    [save],
  );

  return {
    def: h.now,
    change,
    undo,
    redo,
    canUndo: h.past.length > 0,
    canRedo: h.future.length > 0,
    saving,
    error,
    problems: problems.map((p) => ({ ...p, message: said(p.message), fix: said(p.fix) })),
    flush,
    hash,
    settle,
  };
}
