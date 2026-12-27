/** The editor's smaller parts: its keys, the bar above it and what it says about the version shown. */
import {
  ClipboardCheck,
  History,
  ListTree,
  type LucideIcon,
  MessageSquareText,
  Network,
  Plus,
} from "lucide-react";
import { useEffect, useState } from "react";
import type { WorkflowView } from "@/contracts";
import { useCall } from "@/engine";
import { t, tn } from "@/i18n";
import { Button, IconButton, StateIcon, toast, toastError, typing, useShortcut } from "@/kit";
import { useNarrow, useRoomy } from "@/shell/layout";
import { type Def, copy, paste, readClip } from "./model";
import { handsLine, notOwners, sentences } from "./hands";
import { ReadWorkflow } from "./read-first";
import type { Names } from "./names";
import type { Editing } from "./use-editing";
import { type View, viewing } from "./view";

/** Copy, cut, paste, duplicate and select all, when the person is not in a text field. */
export function useSteps({
  def,
  selected,
  only,
  again,
  drop,
  change,
  select,
}: {
  def: Def;
  selected: string[];
  only: boolean;
  again: () => void;
  drop: () => void;
  change: Editing["change"];
  select: (ids: string[]) => void;
}) {
  useEffect(() => {
    if (!only) return;
    const free = (e: Event) =>
      !typing(e.target) && !window.getSelection()?.toString() && !document.querySelector("[role=dialog]");
    const keep = (e: ClipboardEvent) => {
      if (!free(e) || !selected.length) return;
      e.preventDefault();
      e.clipboardData?.setData("text/plain", JSON.stringify(copy(def, selected)));
      if (e.type === "cut") drop();
    };
    const put = (e: ClipboardEvent) => {
      if (!free(e)) return;
      const clip = readClip(e.clipboardData?.getData("text/plain") ?? "");
      if (!clip) return;
      e.preventDefault();
      const x = paste(def, clip);
      change(() => x.def);
      select(x.ids);
    };
    document.addEventListener("copy", keep);
    document.addEventListener("cut", keep);
    document.addEventListener("paste", put);
    return () => {
      document.removeEventListener("copy", keep);
      document.removeEventListener("cut", keep);
      document.removeEventListener("paste", put);
    };
  });
  useShortcut(
    "mod+d",
    () => again(),
    only && selected.length > 0,
    (e) => !typing(e.target),
  );
  useShortcut(
    "mod+a",
    (e) => {
      if (typing(e.target)) document.execCommand("selectAll");
      else select(def.nodes.map((n) => n.id));
    },
    only,
  );
}

export function SavedNote({ editing: e }: { editing: Editing }) {
  if (e.saving === "failed")
    return (
      <button
        type="button"
        title={e.error?.message}
        onClick={() => void e.flush()}
        className="mr-1 rounded-sm px-1 text-sm text-fail hover:bg-hover"
      >
        {t("Not saved. Try again")}
      </button>
    );
  return (
    <span className="mr-2 text-sm text-mute narrow:hidden" aria-live="polite">
      {e.saving === "saved" ? "" : e.saving === "clash" ? t("Not saved") : t("Saving")}
    </span>
  );
}

export function LiveButton({
  view: w,
  editing: e,
  errors,
  onRun,
}: {
  view: WorkflowView;
  editing: Editing;
  errors: number;
  onRun: () => void;
}) {
  const call = useCall();
  const [busy, setBusy] = useState(false);
  const [reading, setReading] = useState(false);
  const changed =
    w.unpublished || !w.live_version || w.state !== "live" || e.saving === "unsaved" || e.saving === "saving";
  if (!changed)
    return (
      <Button kind="primary" onClick={onRun}>
        {t("Run it")}
      </Button>
    );
  const live = async () => {
    setBusy(true);
    try {
      if (!(await e.flush())) return;
      // What somebody else wrote is read in full first.
      if (notOwners(w.hands)) return setReading(true);
      await call("workflows.publish", { id: w.id, hash: e.hash() });
      toast({ title: t("It is live."), tone: "done" });
    } catch (x) {
      toastError(x as Parameters<typeof toastError>[0]);
    } finally {
      setBusy(false);
    }
  };
  return (
    <>
      <Button
        kind="primary"
        busy={busy}
        why={
          errors
            ? tn(errors, "One thing has to be put right first.", "{n} things have to be put right first.")
            : undefined
        }
        onClick={() => void live()}
      >
        {t("Make it live")}
      </Button>
      {reading && <ReadWorkflow id={w.id} onClose={() => setReading(false)} />}
    </>
  );
}

/** Somebody else wrote or changed the version shown: it goes no further than they may until the owner publishes it. */
export function Hands({ view: w, names }: { view: WorkflowView; names: Names }) {
  return (
    <p className="border-b border-line bg-surface px-4 py-2 text-pretty text-fg2">
      {sentences([
        handsLine(w.hands, names),
        t("Until you make it live, it can do only what they may do. Making it live makes it yours."),
      ])}
    </p>
  );
}

export function Clash({ editing: e }: { editing: Editing }) {
  return (
    <div className="flex flex-wrap items-center gap-2 border-b border-line bg-surface px-4 py-2" role="alert">
      <StateIcon tone="needs" />
      <span className="min-w-0 flex-1">
        {t("Someone else changed this workflow while you were editing it.")}
      </span>
      <Button size="sm" onClick={() => e.settle("theirs")}>
        {t("Take theirs")}
      </Button>
      <Button size="sm" onClick={() => e.settle("mine")}>
        {t("Keep mine")}
      </Button>
    </div>
  );
}

export function Tools({
  as,
  palette,
  onPalette,
  onAdd,
  onAsk,
  onRuns,
  onCheck,
  checking,
}: {
  as: View;
  palette: boolean;
  onPalette: () => void;
  onAdd: (anchor: HTMLElement) => void;
  onAsk: () => void;
  onRuns: () => void;
  onCheck: () => void;
  checking: boolean;
}) {
  const narrow = useNarrow();
  const roomy = useRoomy();
  const tool = (icon: LucideIcon, label: string, run: () => void, on?: boolean) => (
    <IconButton icon={icon} label={label} onClick={run} pressed={on} />
  );
  return (
    <div className="absolute left-3 top-3 z-10 flex items-center rounded-md border border-line bg-surface p-0.5">
      {as === "canvas" && (
        <Button
          kind="ghost"
          size="sm"
          icon={Plus}
          aria-pressed={roomy ? palette : undefined}
          onClick={(e) => (roomy ? onPalette() : onAdd(e.currentTarget))}
        >
          {t("Add a step")}
        </Button>
      )}
      <Button kind="ghost" size="sm" icon={MessageSquareText} onClick={onAsk}>
        {t("Change it in words")}
      </Button>
      <Button kind="ghost" size="sm" icon={ClipboardCheck} onClick={onCheck} aria-pressed={checking}>
        {t("Check workflow")}
      </Button>
      {!narrow && (
        <>
          <span className="mx-1 h-4 w-px bg-line-strong" aria-hidden />
          {tool(Network, t("Show as a drawing"), () => viewing.set({ view: "canvas" }), as === "canvas")}
          {tool(ListTree, t("Show as a list"), () => viewing.set({ view: "list" }), as === "list")}
          {tool(History, t("Runs"), onRuns)}
        </>
      )}
    </div>
  );
}

export function ProblemStrip({
  list,
  onPick,
}: {
  list: WorkflowView["problems"];
  onPick: (node: string) => void;
}) {
  const [open, setOpen] = useState(false);
  const errors = list.filter((p) => p.severity === "error").length;
  const first = list[0];
  if (!first) return null;
  return (
    <div className="absolute inset-x-0 bottom-3 z-10 mx-auto w-fit max-w-[min(34rem,calc(100%-13rem))] rounded-md border border-line bg-surface narrow:max-w-[calc(100%-1.5rem)]">
      {open && (
        <ul className="max-h-64 overflow-y-auto border-b border-line p-1">
          {list.map((p, i) => (
            <li key={i}>
              <button
                type="button"
                disabled={!p.node}
                onClick={() => p.node && onPick(p.node)}
                className="flex w-full gap-2 rounded-sm px-2 py-1.5 text-left enabled:hover:bg-hover"
              >
                <StateIcon tone={p.severity === "error" ? "trouble" : "quiet"} className="mt-0.5" />
                <span>
                  <span className="block">{p.message}</span>
                  <span className="block text-sm text-mute">{p.fix}</span>
                </span>
              </button>
            </li>
          ))}
        </ul>
      )}
      <button
        type="button"
        aria-expanded={open}
        onClick={() => setOpen(!open)}
        className="flex w-full items-center gap-2 rounded-md px-3 py-1.5 text-left hover:bg-hover"
      >
        <StateIcon tone={errors ? "trouble" : "quiet"} />
        <span className="min-w-0 truncate">
          {errors
            ? tn(errors, "1 thing to put right", "{n} things to put right")
            : tn(list.length, "1 thing to know", "{n} things to know")}
        </span>
      </button>
    </div>
  );
}
