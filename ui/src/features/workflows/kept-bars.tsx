/** Recovery and conflict review stay on this device, including the comparison. */
import { useState } from "react";
import { t } from "@/i18n";
import { Button, StateIcon, Time, confirm, toast } from "@/kit";
import { connectionFeedback, refusedLine } from "./connection-feedback";
import { sameValue, type Offered } from "./drafts";
import { edgeId, type Def, type Step } from "./model";
import type { Editing } from "./use-editing";

const BAR = "border-b border-line bg-surface px-4 py-2";

function differences(saved: Def, draft: Def) {
  const old = new Map(saved.nodes.map((n) => [n.id, n]));
  const current = new Map(draft.nodes.map((n) => [n.id, n]));
  const name = (n: Step) => n.title || n.id;
  const lines: string[] = [];
  for (const [id, n] of current) {
    const before = old.get(id);
    if (!before) lines.push(t("Added step {step}", { step: name(n) }));
    else if (name(n) !== name(before))
      lines.push(t("Renamed {before} to {after}", { before: name(before), after: name(n) }));
    if (before && !sameValue({ ...before, title: n.title }, n))
      lines.push(t("Changed step {step}", { step: name(n) }));
  }
  for (const [id, node] of old)
    if (!current.has(id)) lines.push(t("Removed step {step}", { step: name(node) }));
  const connections = (d: Def) => d.edges.map((e) => `${edgeId(e)}:${e.type ?? ""}`).sort();
  if (!sameValue(connections(saved), connections(draft))) lines.push(t("Changed connections between steps"));
  if (!sameValue(saved.inputs, draft.inputs) || !sameValue(saved.settings, draft.settings))
    lines.push(t("Changed workflow settings or inputs"));
  return lines;
}

function useDifferences(saved: Def, draft: Def) {
  const [open, setOpen] = useState(false);
  const lines = open ? differences(saved, draft) : [];
  const toggle = (
    <Button size="sm" kind="ghost" aria-expanded={open} onClick={() => setOpen(!open)}>
      {open ? t("Hide differences") : t("See what differs")}
    </Button>
  );
  const shown = open && (
    <div className="mt-2 max-h-64 overflow-y-auto rounded-md border border-line bg-inner px-3 py-1">
      <p className="py-1 text-sm text-mute">{t("Your changes compared with the saved workflow")}</p>
      {lines.length ? (
        <ul className="divide-y divide-line">
          {lines.map((line, i) => (
            <li className="py-1 wrap-anywhere" key={i}>
              {line}
            </li>
          ))}
        </ul>
      ) : (
        <p className="text-sm text-mute">{t("Nothing is different.")}</p>
      )}
    </div>
  );
  return { toggle, shown };
}

export function Clash({ editing: e }: { editing: Editing }) {
  const changes = useDifferences(e.saved, e.def);
  const [busy, setBusy] = useState(false);
  const [message, setMessage] = useState<"review" | "retry">();
  const settle = async (keep: "mine" | "theirs") => {
    setBusy(true);
    setMessage(undefined);
    try {
      if (!(await e.settle(keep))) setMessage("review");
    } catch {
      setMessage("retry");
    } finally {
      setBusy(false);
    }
  };
  return (
    <div className={BAR} role="alert">
      <div className="flex flex-wrap items-center gap-2">
        <StateIcon tone="needs" />
        <div className="min-w-0 flex-1">
          <p>{t("Someone else changed this workflow while you were editing it.")}</p>
          <p className="text-sm text-mute">
            {message === "retry"
              ? t("Could not check the saved workflow. Try again.")
              : !e.stored
                ? t("This device could not set aside your changes. Keep this page open.")
                : message === "review"
                  ? t("Review the latest saved changes before choosing again.")
                  : t("Keeping yours adds a version after theirs. Taking theirs keeps yours on this device.")}
          </p>
        </div>
        {changes.toggle}
        <Button size="sm" disabled={busy} onClick={() => void settle("theirs")}>
          {t("Take theirs")}
        </Button>
        <Button size="sm" disabled={busy} onClick={() => void settle("mine")}>
          {t("Keep mine")}
        </Button>
      </div>
      {changes.shown}
    </div>
  );
}

export function NotSaved({ editing: e, onPick }: { editing: Editing; onPick: (id: string) => void }) {
  const source = e.dataConnection?.node;
  const line = refusedLine(e.def, e.dataConnection);
  const feedback = line && connectionFeedback(e.def, line, e.dataConnection?.reason);
  return (
    <div className={BAR} role="alert">
      <div className="flex flex-wrap items-center gap-2">
        <StateIcon tone="trouble" />
        <div className="min-w-0 flex-1">
          <p>
            {e.credential
              ? t("Remove the sign-in value from the workflow. Use a saved secret instead.")
              : e.dataConnection
                ? t("A data connection does not fit these steps.")
                : t("The workflow could not be saved.")}
          </p>
          {e.dataConnection && (
            <>
              {feedback && <p className="text-sm">{feedback.message}</p>}
              <p className="text-sm text-mute">
                {feedback?.fix ?? t("Choose a matching data type and path, or remove the line.")}
              </p>
            </>
          )}
          <p className="text-sm text-mute">
            {e.stored
              ? t("Your changes are kept on this device.")
              : t("This device could not keep a copy. Keep this page open until it is saved.")}
          </p>
        </div>
        {source ? (
          <Button size="sm" onClick={() => onPick(source)}>
            {t("Review connection")}
          </Button>
        ) : (
          <Button size="sm" disabled={e.credential || !!e.dataConnection} onClick={() => void e.flush()}>
            {t("Try again")}
          </Button>
        )}
      </div>
    </div>
  );
}

export function KeptCopies({ editing: e }: { editing: Editing }) {
  if (!e.offered.length) return null;
  return (
    <ul aria-label={t("Changes kept on this device")} className="max-h-80 shrink-0 overflow-y-auto">
      {e.offered.map((copy) => (
        <Copy key={copy.key} editing={e} copy={copy} />
      ))}
    </ul>
  );
}

function Copy({ editing: e, copy }: { editing: Editing; copy: Offered }) {
  const changes = useDifferences(e.saved, copy.def);
  const [busy, setBusy] = useState(false);
  const bring = async () => {
    setBusy(true);
    try {
      if (!(await e.bringBack(copy.key)))
        toast(t("Save or sort out what is on screen before bringing these back."));
    } catch {
      toast(t("Could not check the saved workflow. Try again."));
    } finally {
      setBusy(false);
    }
  };
  const discard = async () => {
    if (
      await confirm({
        title: t("Discard these unsaved changes?"),
        about: t("They are only on this device and cannot be brought back afterwards."),
        action: t("Discard"),
        danger: true,
      })
    )
      await e.discard(copy.key);
  };
  return (
    <li className={BAR}>
      <div className="flex flex-wrap items-center gap-2">
        <StateIcon tone="needs" />
        <span className="min-w-0 flex-1">
          <span className="block">
            {copy.volatile
              ? t("Unsaved changes are still in this window.")
              : t("Unsaved changes are kept on this device.")}
          </span>
          <Time at={copy.at} className="block text-sm text-mute" />
        </span>
        {changes.toggle}
        <Button size="sm" kind="ghost" disabled={busy} onClick={() => void discard()}>
          {t("Discard")}
        </Button>
        <Button size="sm" busy={busy} onClick={() => void bring()}>
          {t("Bring them back")}
        </Button>
      </div>
      {changes.shown}
    </li>
  );
}
