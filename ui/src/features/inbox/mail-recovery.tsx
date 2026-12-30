import { useEffect, useEffectEvent, useRef, useState, type ComponentProps } from "react";
import type { MailEditor, MailRecoveryVersion, UnfinishedReply } from "@/contracts";
import { useCall, useCurrentServer } from "@/engine";
import { t } from "@/i18n";
import { Button } from "@/kit";
import { Composer } from "./composer";
import type { Draft } from "./drafts";

type Props = ComponentProps<typeof Composer>;
type State = {
  editor?: MailEditor;
  version?: string;
  stored?: string;
  separate?: boolean;
  status: "checking" | "ready" | "restored" | "writing" | "failed" | "conflict" | "manual";
};

export type Recovery = {
  notice: React.ReactNode;
  pending: boolean;
  mustCheck: boolean;
  blockDiscard: boolean;
  conflict: boolean;
  begin: () => void;
  settled: () => void;
  guard?: MailRecoveryVersion;
  discard: (key: string) => void;
};

// The host's port can change between launches. Only a local host owner is
// offered this operation. A separate credential always opens a separate slot.
export async function mailLogin(token: string) {
  if (!token || !crypto.subtle) throw Error();
  const input = new TextEncoder().encode("chausar.mail-recovery.v1\0" + token);
  const bytes = new Uint8Array(await crypto.subtle.digest("SHA-256", input));
  return Array.from(bytes, (n) => n.toString(16).padStart(2, "0")).join("");
}

function contents(draft?: Draft): UnfinishedReply | undefined {
  if (!draft || (!draft.text && !draft.cc && !draft.files?.length && draft.subject == null && !draft.parent))
    return;
  const { key, text, files, revision, parent, subject, cc, source_draft } = draft;
  return { key, text, files: files ?? [], revision: revision ?? "", parent, subject, cc, source_draft };
}

function reopen(reply: UnfinishedReply): Draft {
  const files = (reply.files ?? []).map((file) => {
    if (!file.path || !file.version) throw Error();
    return { ...file, path: file.path, version: file.version };
  });
  return {
    key: reply.key,
    checkpoint: reply.key,
    text: reply.text,
    revision: reply.revision,
    files,
    cc: reply.cc ?? undefined,
    parent: reply.parent ?? undefined,
    subject: reply.subject ?? undefined,
    source_draft: reply.source_draft ?? undefined,
  };
}

export function MailComposer(props: Props) {
  const { scope, view, thread, drafts, put, clear, refresh } = props;
  const draft = drafts[scope];
  const { token } = useCurrentServer();
  const call = useCall();
  const [state, set] = useState<State>({ status: "checking" });
  const [attempt, retry] = useState(0);
  const revision = view.reply_revision;
  const identity = view.mail_edit!;
  const stored = state.stored;
  const missingSource = !!draft?.source_draft && !props.saved.some((m) => m.id === draft.source_draft);
  const current = contents(draft);
  const editKey = current?.key;
  const changed = editKey !== stored;
  const pending = state.status === "checking" || state.status === "writing";
  const conflict = state.status === "conflict" || missingSource;
  const mustCheck =
    (conflict && !state.separate) || (state.status === "failed" && !state.version && !!draft?.checkpoint);
  const check = () => {
    set({ status: "checking" });
    retry((n) => n + 1);
  };

  // Read outside the query cache. Never let a slow read replace new typing,
  // or adopt somebody else's version as the base of this window's edits.
  // Remember only the identity of the edit handed off. The owner can type
  // again while the read runs, or retry this read after a temporary failure.
  const handoff = useRef<{ scope: string; key: string; checkpoint?: string } | null>(null);
  const currentEdit = useEffectEvent(() =>
    handoff.current?.scope === scope ? handoff.current.key : drafts[scope]?.key,
  );
  const opened = useEffectEvent(
    (editor: MailEditor, version: string, saved?: UnfinishedReply | null, submitted?: string | null) => {
      const local = drafts[scope];
      const sent = handoff.current;
      handoff.current = null;
      // A failed dispatch can still leave the exact edit in the outbox. Never
      // autosave or resend that edit, and never clear later typing on its behalf.
      if (local && local.key === submitted) {
        clear(scope, local.key);
        if (saved) put(scope, reopen(saved));
        set({ editor, version, stored: saved?.key, status: saved ? "restored" : "ready" });
      } else if (
        local &&
        !saved &&
        sent?.scope === scope &&
        submitted === sent.key &&
        local.checkpoint === sent.checkpoint
      ) {
        // The outbox consumed this edit's previous save. Keep the newer
        // words and use the confirmed empty slot for their first autosave.
        props.checkpoint?.(scope, local.checkpoint, undefined);
        set({ editor, version, status: "ready" });
      } else if (saved && !local) {
        put(scope, reopen(saved));
        set({ editor, version, stored: saved.key, status: "restored" });
      } else if (local && local.key !== saved?.key && local.checkpoint !== saved?.key) {
        if (local.key === local.checkpoint) {
          clear(scope, local.key);
          if (saved) put(scope, reopen(saved));
          set({ editor, version, stored: saved?.key, status: saved ? "restored" : "ready" });
        } else set({ status: "conflict", separate: true });
      } else {
        if (saved && local && local.checkpoint !== saved.key)
          props.checkpoint?.(scope, local.checkpoint, saved.key);
        set({ editor, version, stored: saved?.key, status: "ready" });
      }
    },
  );

  useEffect(() => {
    let live = true;
    void (async () => {
      try {
        const login = await mailLogin(token);
        if (!live) return;
        const editor = { thread_id: thread, mail_edit: identity, reply_revision: revision, login };
        // A follow-up in this open thread invalidates the save version, not
        // the editor. Keep focus, undo and the explanation for a stale suggestion.
        set((was) => ({
          status: "checking",
          editor:
            was.editor?.thread_id === thread &&
            was.editor.mail_edit === identity &&
            was.editor.login === login
              ? editor
              : undefined,
        }));
        const result = await call("inbox.mail_recovery", { ...editor, check_key: currentEdit() });
        if (live) opened(editor, result.version, result.reply, result.submitted_key);
      } catch {
        if (live) set({ status: "failed" });
      }
    })();
    return () => {
      live = false;
    };
  }, [attempt, token, thread, identity, revision, call, missingSource]);

  const write = async (reply?: UnfinishedReply, discardKey?: string) => {
    const { editor, version } = state;
    if (!editor || !version) return;
    const writing: State = { ...state, status: "writing" };
    set(writing);
    try {
      const result = await call("inbox.keep_mail_reply", { editor, version, reply });
      if (discardKey) clear(scope, discardKey);
      props.checkpoint?.(scope, stored, reply?.key);
      set((was) =>
        was === writing ? { editor, version: result.version, stored: reply?.key, status: "ready" } : was,
      );
    } catch (error) {
      const conflict = (error as { code?: string }).code === "conflict";
      set((was) => (was === writing ? { ...state, status: conflict ? "conflict" : "failed" } : was));
    }
  };
  const stale =
    !!current &&
    (current.revision !== revision ||
      (!!current.cc &&
        (current.cc.source !== view.reply_copies?.source ||
          current.cc.updated !== view.reply_copies?.mailbox_updated_at)));
  const ready =
    changed && !stale && !missingSource && (state.status === "ready" || state.status === "restored");
  const save = useEffectEvent(() => {
    if (ready) void write(current);
  });
  // Don't leave a long-lived memory-only edit when the owner promptly
  // switches to another conversation. The call stays on its original engine.
  useEffect(() => () => save(), []);
  useEffect(() => {
    if (!ready) return;
    const timer = setTimeout(save, editKey ? 650 : 0);
    return () => clearTimeout(timer);
  }, [ready, editKey]);

  const failed = state.status === "failed";
  function notice() {
    if (mustCheck) return t("Check again before continuing. Your edits are still here.");
    if (conflict)
      return t(
        "Another reply or draft changed. Your edits are still here. Save a separate draft or check again.",
      );
    if (failed)
      return current || stored
        ? t("Could not keep this reply. Keep this window open and try again.")
        : t("Could not check for an unfinished reply.");
    if (state.status === "checking") return t("Checking for an unfinished reply…");
    if (stale) return t("Review the latest messages to keep your changes.");
    if (changed || state.status === "writing") return t("Saving on this computer…");
    if (state.status === "restored") return t("Unfinished reply restored. Check it before sending.");
    return t("Saved on this computer. Nothing sent.");
  }
  const recovery: Recovery = {
    pending,
    mustCheck,
    blockDiscard: mustCheck && !missingSource,
    conflict,
    guard:
      state.editor && state.version && !conflict
        ? { login: state.editor.login, version: state.version }
        : undefined,
    begin: () => set({ ...state, status: "manual" }),
    settled: () => {
      handoff.current = draft ? { scope, key: draft.key, checkpoint: draft.checkpoint } : null;
      check();
    },
    discard: (key) => {
      if (key !== draft?.key || pending) return;
      // Even the first write can have committed before its answer was lost.
      // Compare the version before clearing anything in that case.
      if (conflict || !state.version) {
        clear(scope, key);
        check();
      } else void write(undefined, key);
    },
    notice: (current || stored || failed || conflict || state.status === "writing") && (
      <div className="flex flex-wrap items-center gap-1 text-xs text-mute">
        <span role="status">{notice()}</span>
        {(failed || conflict) && (
          <Button
            size="sm"
            onClick={() => {
              refresh();
              check();
            }}
          >
            {t("Check again")}
          </Button>
        )}
      </div>
    ),
  };
  // A clean in-memory copy may have been sent or discarded in a second window
  // while this conversation was closed. Only display it after rechecking.
  if (draft?.checkpoint && draft.key === draft.checkpoint && !state.editor && !conflict)
    return <div className="py-2">{recovery.notice}</div>;
  return <Composer {...props} recovery={recovery} />;
}
