import { MessageSquareQuote } from "lucide-react";
import { useLayoutEffect, useRef, useState } from "react";
import type { File as WorkspaceFile, Me } from "@/contracts";
import { asError, useCall, useHasAll, useOp, useWorkspace } from "@/engine";
import { draftStore, quotedDraft, useDraftKey } from "@/features/chat/drafts";
import { t } from "@/i18n";
import { Button, ErrorNote } from "@/kit";
import { go } from "@/shell/router";

export type FileSelection = { file: WorkspaceFile; words: string; lines: string; start: number };

/** Textarea offsets count a Windows line break as one character. Exclude a trailing
 * line break from the range so selecting up to the next line quotes the right lines. */
export function selectedText(file: WorkspaceFile, field: HTMLTextAreaElement): FileSelection | null {
  const { selectionStart: start, selectionEnd: end, value } = field;
  if (start === end) return null;
  const words = value.slice(start, end).replace(/\n$/, "");
  const first = value.slice(0, start).split("\n").length;
  const last = first + words.split("\n").length - 1;
  const lines = first === last ? t("Line {n}", { n: first }) : t("Lines {first}–{last}", { first, last });
  return { file, words, lines, start };
}

const required = ["files.read", "conversations.create", "messages.send"] as const;
function allowed(me: Me | undefined, ws: string) {
  return (
    !!me &&
    me.role !== "viewer" &&
    (!me.workspaces || me.workspaces.includes(ws)) &&
    required.every((op) => !me.may || me.may.includes(op))
  );
}

function matches(a: WorkspaceFile, b: WorkspaceFile) {
  return (
    a.workspace_id === b.workspace_id &&
    a.id === b.id &&
    a.path === b.path &&
    a.version === b.version &&
    a.sha256 === b.sha256 &&
    b.state === "live" &&
    !b.draft &&
    !b.withheld
  );
}

export function QuoteInChat({
  current,
  selection,
  unsaved,
  refresh,
}: {
  current: WorkspaceFile;
  selection: FileSelection | null;
  unsaved: boolean;
  refresh: () => void;
}) {
  const supported = useHasAll(required);
  const me = useOp("people.me", {}).data;
  const ws = useWorkspace();
  const key = useDraftKey("new");
  if (!supported || !me || !allowed(me, ws.id) || current.workspace_id !== ws.id) return null;
  if (!selection) return <p className="text-sm text-mute">{t("Select text to quote it in a new chat.")}</p>;
  const why = blocked(selection, current, unsaved);
  return (
    <QuoteAction
      key={JSON.stringify([key, selection.start, selection.words.length, current.version, why])}
      selection={selection}
      why={why}
      draftKey={key}
      me={me}
      refresh={refresh}
    />
  );
}

function blocked(selection: FileSelection, current: WorkspaceFile, unsaved: boolean) {
  if (unsaved) return t("Save your changes or a copy, then select the saved text to quote it.");
  if (current.draft || current.withheld) return t("This file is not ready to share.");
  if (!matches(selection.file, current)) return t("This file changed. Select the saved text again.");
  if (!selection.words.trim()) return t("Select some text to quote.");
  if (selection.words.length > 4000) return t("Select up to 4,000 characters");
  return null;
}

function QuoteAction({
  selection,
  why,
  draftKey,
  me,
  refresh,
}: {
  selection: FileSelection;
  why: string | null;
  draftKey: string;
  me: Me;
  refresh: () => void;
}) {
  const call = useCall();
  const pending = useRef<AbortController | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, fail] = useState<{ message: string } | null>(null);
  const current = selection.file;
  // Never complete a delayed handoff after switching file, selection, person or workspace.
  useLayoutEffect(() => () => pending.current?.abort(), []);
  const quote = async () => {
    if (why || pending.current) return;
    const ctl = new AbortController();
    pending.current = ctl;
    setBusy(true);
    fail(null);
    try {
      const [latest, person] = await Promise.all([
        call("files.read", { id: current.id, encoding: "text" }, ctl.signal),
        call("people.me", {}, ctl.signal),
      ]);
      if (ctl.signal.aborted) return;
      if (
        !allowed(person, current.workspace_id) ||
        person.device_id !== me.device_id ||
        person.role !== me.role
      ) {
        fail({ message: t("Your access changed. Reopen the file before quoting it.") });
        return;
      }
      if (
        !matches(current, latest.file) ||
        latest.text
          ?.replace(/\r\n?/g, "\n")
          .slice(selection.start, selection.start + selection.words.length) !== selection.words
      ) {
        fail({ message: t("This file changed. Select the saved text again.") });
        refresh();
        return;
      }
      const header = [current.path, t("Version {n}", { n: current.version }), selection.lines].join(" · ");
      const source = draftStore(draftKey);
      const text = quotedDraft(source.get().text, header + "\n" + selection.words);
      if (new TextEncoder().encode(text).length > 400_000) {
        fail({ message: t("Shorten your new chat draft before adding this quote.") });
        return;
      }
      source.set((d) => ({ ...d, text }));
      go("/chat/new");
    } catch (e) {
      if (!ctl.signal.aborted) fail(asError(e));
    } finally {
      if (!ctl.signal.aborted) {
        pending.current = null;
        setBusy(false);
      }
    }
  };
  return (
    <div className="flex flex-wrap items-center gap-2 text-sm">
      <Button size="sm" icon={MessageSquareQuote} busy={busy} disabled={!!why} onClick={() => void quote()}>
        {t("Quote in new chat")}
      </Button>
      <p role="status" className="text-fg2">
        {why ?? selection.lines}
      </p>
      {error && <ErrorNote error={error} />}
    </div>
  );
}
