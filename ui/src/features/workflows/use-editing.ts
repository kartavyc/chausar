/** The workflow on screen, with undo and private recovery until the engine confirms its save. */
import { useCallback, useEffect, useEffectEvent, useLayoutEffect, useMemo, useRef, useState } from "react";
import type { WorkflowProblem, WorkflowView } from "@/contracts";
import { said } from "@/i18n/said";
import { asError, useCall, useCurrentServer, useOp, useStatus, useWorkspace } from "@/engine";
import type { DataConnectionRefusal } from "./connection-feedback";
import {
  type DraftNote,
  type Kept,
  type Offered,
  availableDrafts,
  dropDraft,
  hasInlineCredential,
  holdDraft,
  judge,
  keepDraft,
  readDraft,
  sameValue,
  scopeOf,
  withDraft,
  writerId,
} from "./drafts";
import { type Def, defOf } from "./model";

type History = { past: Def[]; now: Def; future: Def[]; merge: string | null; at: number };
type RestoreReview = { hash: string; draft: Def };
const DEPTH = 200;
const PAUSE = 400;
const SITTING = 1500;

export type Saving = "saved" | "saving" | "unsaved" | "clash" | "failed";
export type Editing = {
  def: Def;
  saved: Def;
  change: (f: (d: Def) => Def, merge?: string) => void;
  undo: () => void;
  redo: () => void;
  canUndo: boolean;
  canRedo: boolean;
  saving: Saving;
  credential: boolean;
  dataConnection?: DataConnectionRefusal;
  problems: WorkflowProblem[];
  flush: () => Promise<boolean>;
  hash: () => string;
  settle: (keep: "mine" | "theirs") => Promise<boolean>;
  stored: boolean;
  offered: Offered[];
  bringBack: (key: string) => Promise<boolean>;
  discard: (key: string) => Promise<boolean>;
  restore: (version: number, reviewed?: RestoreReview) => Promise<boolean>;
};

const step = (x: History, now: Def): History => ({
  past: [...x.past, x.now].slice(-DEPTH),
  now,
  future: [],
  merge: null,
  at: 0,
});
const baseOf = (v: WorkflowView) => ({ def: defOf(v.definition), revision: v.revision, hash: v.hash });
const interrupted = (code: string) => code === "unavailable" || code === "timeout";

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
  const [problems, setProblems] = useState(view.problems);
  const [dataConnection, setDataConnection] = useState<Editing["dataConnection"]>();
  const [stored, setStored] = useState(true);
  const credential = useMemo(() => hasInlineCredential(h.now), [h.now]);
  const [offered, setOffered] = useState<Offered[]>([]);
  const [saved, setSaved] = useState(h.now);
  const [other, setOther] = useState<WorkflowView | null>(null);
  const history = useRef(h);
  const kept = useRef({ def: h.now, revision: view.revision, hash: view.hash });
  const clash = useRef<WorkflowView | null>(null);
  const sent = useRef<Kept["sent"]>(undefined);
  const note = useRef<DraftNote>(undefined);
  const going = useRef<{ def: Def; done: Promise<boolean> } | null>(null);
  const choosing = useRef(false);
  const timer = useRef<ReturnType<typeof setTimeout>>(undefined);
  const saveAfter = useRef(0);
  const retryOnConnection = useRef(false);
  const safe = useRef(true);
  const id = view.id;

  const server = useCurrentServer();
  const workspace = useWorkspace();
  const me = useOp("people.me", {}).data;
  const person =
    me && (me.device_id ? JSON.stringify([me.role, me.device_id]) : me.role === "owner" ? "owner" : null);
  const scope = person ? scopeOf(server.url, workspace.id, person, id) : null;
  const [writer] = useState(writerId);
  const own = scope ? scope + writer : null;
  const ownKey = useRef(own);

  const markClash = useCallback((v: WorkflowView | null) => {
    clash.current = v;
    setOther(v);
    if (v) setSaving("clash");
  }, []);

  const record = useCallback(
    (): Kept => ({
      at: Date.now(),
      base: { def: kept.current.def, revision: kept.current.revision },
      def: history.current.now,
      sent: sent.current,
      note: note.current,
    }),
    [],
  );
  const persist = useCallback(() => {
    const key = ownKey.current;
    const clean =
      history.current.now === kept.current.def && !going.current && !clash.current && !sent.current;
    const ok = clean || (key !== null && keepDraft(key, record(), true));
    if (clean && key) dropDraft(key);
    safe.current = ok;
    setStored(ok);
    return ok;
  }, [record]);

  const replace = useCallback((next: History) => {
    history.current = next;
    setH(next);
  }, []);
  const show = useCallback(
    (v: WorkflowView) => {
      const next = baseOf(v);
      kept.current = next;
      setSaved(next.def);
      markClash(null);
      sent.current = undefined;
      retryOnConnection.current = false;
      setProblems(v.problems);
      setDataConnection(undefined);
      replace(step(history.current, next.def));
      setSaving("saved");
    },
    [markClash, replace],
  );

  const dirty = useCallback(() => history.current.now !== kept.current.def || !!sent.current, []);
  const save = useCallback(
    async (afterPause = false) => {
      while (going.current) {
        const { def, done } = going.current;
        if (!(await done) && history.current.now === def) return false;
      }
      if (choosing.current || clash.current) return false;
      if (afterPause && Date.now() < saveAfter.current) return false;
      if (!dirty()) return true;
      const def = history.current.now;
      if (hasInlineCredential(def)) {
        setSaving("failed");
        return false;
      }
      setSaving("saving");
      retryOnConnection.current = false;
      const why = note.current;
      const run = (async () => {
        // Metadata edits can change the revision without touching the graph. Retry once, after
        // checking it, and keep the next CAS even after the user has chosen to keep their copy.
        for (let attempt = 0; attempt < 2; attempt++) {
          const base = kept.current;
          const previous = sent.current;
          const request = { def, revision: base.revision + 1 };
          sent.current = request;
          persist();
          try {
            const w = await call("workflows.save", {
              id,
              definition: def,
              revision: base.revision,
              note: why,
            });
            return { def, revision: w.revision, hash: w.hash, problems: w.problems };
          } catch (e) {
            const error = asError(e);
            if (error.code !== "conflict") {
              if (!interrupted(error.code)) sent.current = previous;
              throw error;
            }
            sent.current = previous;
            const v = await call("workflows.get", { id });
            const current = baseOf(v);
            const stands = judge({ ...record(), def, sent: previous }, current);
            if (stands === "same") return { ...current, def, problems: v.problems };
            if (stands === "clash") {
              markClash(v);
              throw error;
            }
            kept.current = current;
            sent.current = undefined;
          }
        }
        throw new Error("Workflow changed again during save");
      })()
        .then(({ problems, ...base }) => {
          kept.current = base;
          setSaved(base.def);
          sent.current = undefined;
          if (note.current === why) note.current = undefined;
          setProblems(problems);
          setDataConnection(undefined);
          setSaving(dirty() ? "unsaved" : "saved");
          return true;
        })
        .catch((e: unknown) => {
          const error = asError(e);
          retryOnConnection.current = interrupted(error.code);
          const rejectedConnection = error.get("kind") === "workflow_data_connection";
          if (error.code === "invalid_input" && history.current.now !== def && !clash.current) {
            // The pending autosave or flush can now check the newer draft.
            setSaving(dirty() ? "unsaved" : "saved");
            return true;
          }
          setDataConnection(
            rejectedConnection
              ? {
                  node: error.get("node"),
                  from: error.get("from"),
                  to: error.get("to"),
                  port: error.get("port"),
                  type: error.get("type"),
                  reason: error.get("reason"),
                }
              : undefined,
          );
          setSaving(clash.current ? "clash" : "failed");
          return false;
        })
        .finally(() => {
          going.current = null;
          persist();
        });
      going.current = { def, done: run };
      return run;
    },
    [call, dirty, id, markClash, persist, record],
  );

  const schedule = useCallback(() => {
    clearTimeout(timer.current);
    saveAfter.current = Date.now() + PAUSE;
    timer.current = setTimeout(() => void save(true), PAUSE);
  }, [save]);
  const changed = useCallback(
    (next: History) => {
      setDataConnection(undefined);
      replace(next);
      if (clash.current && !dirty()) markClash(null);
      if (!clash.current) {
        setSaving(dirty() || going.current || choosing.current ? "unsaved" : "saved");
        schedule();
      }
      persist();
    },
    [dirty, markClash, persist, replace, schedule],
  );

  useEffect(() => {
    if (
      going.current ||
      choosing.current ||
      clash.current ||
      dirty() ||
      view.revision < kept.current.revision
    )
      return;
    setProblems(view.problems);
    if (view.revision === kept.current.revision) return;
    const base = baseOf(view);
    if (sameValue(base.def, kept.current.def)) {
      kept.current = { ...base, def: history.current.now };
      return;
    }
    note.current = "Edited after a change made elsewhere";
    show(view);
  }, [view, dirty, show, saving]);

  useEffect(() => {
    ownKey.current = own;
    const release = own ? holdDraft(own) : undefined;
    persist();
    return release;
  }, [own, persist]);

  const refreshCopies = useCallback(() => {
    if (!scope || !own) return;
    void availableDrafts(scope, own).then(setOffered);
  }, [scope, own]);
  useEffect(() => {
    refreshCopies();
    window.addEventListener("storage", refreshCopies);
    window.addEventListener("focus", refreshCopies);
    return () => {
      window.removeEventListener("storage", refreshCopies);
      window.removeEventListener("focus", refreshCopies);
    };
  }, [refreshCopies]);

  useEffect(
    () => () => {
      clearTimeout(timer.current);
      if (dirty() && !clash.current && !choosing.current) void save();
    },
    [dirty, save],
  );

  const online = useStatus().state === "online";
  const reconnect = useEffectEvent(() => {
    if (!retryOnConnection.current) return;
    const remaining = saveAfter.current - Date.now();
    if (remaining <= 0) {
      void save();
    } else {
      clearTimeout(timer.current);
      timer.current = setTimeout(() => void save(true), remaining);
    }
  });
  useEffect(() => {
    if (online) reconnect();
  }, [online]);

  useEffect(() => {
    const ask = (e: BeforeUnloadEvent) => {
      if (!safe.current && dirty()) e.preventDefault();
    };
    window.addEventListener("beforeunload", ask);
    return () => window.removeEventListener("beforeunload", ask);
  }, [dirty]);

  const change = useCallback(
    (f: (d: Def) => Def, merge: string | null = null) => {
      const x = history.current;
      const next = f(x.now);
      if (next === x.now) return;
      const at = Date.now();
      const joined = merge !== null && merge === x.merge && at - x.at < SITTING;
      changed({ past: joined ? x.past : [...x.past, x.now].slice(-DEPTH), now: next, future: [], merge, at });
    },
    [changed],
  );
  const undo = useCallback(() => {
    const x = history.current;
    const last = x.past.at(-1);
    if (last)
      changed({ past: x.past.slice(0, -1), now: last, future: [x.now, ...x.future], merge: null, at: 0 });
  }, [changed]);
  const redo = useCallback(() => {
    const x = history.current;
    const [next, ...future] = x.future;
    if (next) changed({ past: [...x.past, x.now], now: next, future, merge: null, at: 0 });
  }, [changed]);
  const flush = useCallback(async () => {
    clearTimeout(timer.current);
    for (let n = 0; n < 4 && (going.current || dirty()); n++) if (!(await save())) return false;
    return !choosing.current && !clash.current && !going.current && !dirty();
  }, [dirty, save]);
  const hash = useCallback(() => kept.current.hash, []);

  /** Serialize explicit choices with saves. Edits that arrive meanwhile still stay on screen. */
  const choose = useCallback(
    async (run: () => Promise<boolean>) => {
      if (choosing.current || going.current) return false;
      choosing.current = true;
      try {
        return await run();
      } finally {
        choosing.current = false;
        persist();
        if (dirty() && !clash.current) schedule();
      }
    },
    [dirty, persist, schedule],
  );

  const settle = useCallback(
    async (keep: "mine" | "theirs") => {
      const reviewed = clash.current;
      if (!reviewed) return false;
      const done = await choose(async () => {
        const v = await call("workflows.get", { id });
        if (clash.current !== reviewed) return false;
        const current = baseOf(v);
        if (!sameValue(current.def, defOf(reviewed.definition))) {
          markClash(v);
          return false;
        }
        if (keep === "theirs") {
          // Never replace the work on screen if the device couldn't keep it.
          if (!scope || !keepDraft(scope + writerId(), record())) return false;
          note.current = "Edited after a change made elsewhere";
          show(v);
          refreshCopies();
          return true;
        }
        kept.current = current;
        note.current = "Kept my version over another change";
        sent.current = undefined;
        markClash(null);
        return true;
      });
      return done && (keep === "theirs" || (await save()));
    },
    [call, choose, id, markClash, record, refreshCopies, save, scope, show],
  );

  const bringBack = useCallback(
    async (key: string) => {
      if (!scope || !key.startsWith(scope) || key === own || !(await flush())) return false;
      const done = await choose(async () => {
        const v = await call("workflows.get", { id });
        if (dirty()) return false;
        return withDraft(key, () => {
          const copy = readDraft(key);
          if (!copy || dirty()) return false;
          const current = baseOf(v);
          const stands = judge(copy, current);
          if (stands === "same") {
            dropDraft(key);
            return true;
          }
          kept.current = stands === "clash" ? { ...copy.base, hash: "" } : current;
          note.current = copy.note;
          sent.current = copy.sent;
          markClash(stands === "clash" ? v : null);
          changed(step(history.current, copy.def));
          if (safe.current) dropDraft(key);
          return true;
        });
      });
      refreshCopies();
      return done;
    },
    [call, changed, choose, dirty, flush, id, markClash, own, refreshCopies, scope],
  );
  const discard = useCallback(
    async (key: string) => {
      if (!scope || !key.startsWith(scope) || key === own) return false;
      const done = await withDraft(key, () => {
        dropDraft(key);
        return true;
      });
      refreshCopies();
      return done;
    },
    [own, refreshCopies, scope],
  );

  // A restore can be waiting for an autosave when the editor closes, the device
  // reconnects or its workspace or role changes. The original review ends there.
  const restoreSession = useRef(0);
  useLayoutEffect(
    () => () => {
      restoreSession.current++;
    },
    [scope, online],
  );
  const restore = useCallback(
    async (version: number, reviewed?: RestoreReview) => {
      const session = restoreSession.current;
      const currentSession = () => session === restoreSession.current;
      const draft = reviewed?.draft ?? history.current.now;
      if (!scope || !online || history.current.now !== draft || !(await flush()) || !currentSession())
        return false;
      return choose(async () => {
        if (dirty() || history.current.now !== draft) return false;
        const hash = reviewed?.hash ?? (await call("workflows.get", { id, version })).hash;
        if (!currentSession() || dirty() || history.current.now !== draft) return false;
        const request = { id, version, revision: kept.current.revision, hash };
        // The engine compares both the draft revision and the version's reviewed content before writing.
        try {
          await call("workflows.restore", request);
        } catch (error) {
          if (currentSession() && asError(error).code === "conflict") {
            // The review is stale even if the latest draft cannot be loaded.
            const v = await call("workflows.get", { id }).catch(() => undefined);
            if (!v || !currentSession()) throw error;
            const current = baseOf(v);
            if (sameValue(current.def, kept.current.def)) {
              kept.current = { ...current, def: kept.current.def };
            } else {
              if (dirty()) markClash(v);
              else {
                note.current = "Edited after a change made elsewhere";
                show(v);
              }
            }
          }
          throw error;
        }
        if (!currentSession()) return true;
        const v = await call("workflows.get", { id });
        if (!currentSession()) return true;
        if (!dirty()) show(v);
        else if (!sameValue(baseOf(v).def, kept.current.def)) markClash(v);
        return true;
      });
    },
    [call, choose, dirty, flush, id, markClash, online, scope, show],
  );

  const comparedWith = other ? defOf(other.definition) : saved;
  return {
    def: h.now,
    saved: comparedWith,
    change,
    undo,
    redo,
    canUndo: h.past.length > 0,
    canRedo: h.future.length > 0,
    saving,
    credential,
    dataConnection,
    problems: problems.map((p) => ({ ...p, message: said(p.message), fix: said(p.fix) })),
    flush,
    hash,
    settle,
    stored,
    offered: scope
      ? offered.filter((copy) => copy.key.startsWith(scope) && !sameValue(copy.def, comparedWith))
      : [],
    bringBack,
    discard,
    restore,
  };
}
