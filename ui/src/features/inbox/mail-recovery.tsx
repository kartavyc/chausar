import { useEffect, useEffectEvent, useRef, useState, type ComponentProps } from "react";
import type { MailEditor, MailRecoveryVersion, UnfinishedReply } from "@/contracts";
import { useCall, useCurrentServer } from "@/engine";
import { t } from "@/i18n";
import { Button } from "@/kit";
import { Composer } from "./composer";
import type { LocalChoices } from "./local-drafts";
import type { Draft } from "./drafts";

type Props = ComponentProps<typeof Composer>;
type Autosave = { key?: string; onLeave?: { reply?: UnfinishedReply } };
type State = {
  editor?: MailEditor;
  version?: string;
  stored?: string;
  separate?: boolean;
  status: "checking" | "ready" | "restored" | "writing" | "failed" | "conflict" | "manual";
};

export type Recovery = {
  choices?: LocalChoices;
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
  if (
    !draft ||
    (!draft.name &&
      !draft.text &&
      !draft.cc &&
      !draft.files?.length &&
      draft.subject == null &&
      !draft.parent)
  )
    return;
  const { name, key, text, files, revision, parent, subject, cc, source_draft } = draft;
  return { name, key, text, files: files ?? [], revision: revision ?? "", parent, subject, cc, source_draft };
}

function reopen(reply: UnfinishedReply, local_id?: string | null): Draft {
  const files = (reply.files ?? []).map((file) => {
    if (!file.path || !file.version) throw Error();
    return { ...file, path: file.path, version: file.version };
  });
  return {
    name: reply.name ?? undefined,
    local_id: local_id ?? undefined,
    before: undefined,
    checkingSend: undefined,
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
  const { scope, view, thread, drafts, put, clear, refresh, writes } = props;
  const saving = useRef<Autosave>(undefined);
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
    view.draft_block === "delivery_pending" ||
    (conflict && !state.separate) ||
    (state.status === "failed" && !state.version && !!draft?.checkpoint);
  const check = () => {
    set({ status: "checking" });
    retry((n) => n + 1);
  };

  // Read outside the query cache. Never let a slow read replace new typing,
  // or adopt somebody else's version as the base of this window's edits.
  const currentEdit = useEffectEvent(() => drafts[scope]);
  const opened = useEffectEvent(
    (editor: MailEditor, version: string, saved?: UnfinishedReply | null, submitted?: string | null) => {
      const local = drafts[scope];
      const sent = local?.checkingSend;
      if (local && sent) put(scope, { ...local, checkingSend: undefined });
      // A failed dispatch can still leave the exact edit in the outbox. Never
      // autosave or resend that edit, and never clear later typing on its behalf.
      if (local && local.key === submitted) {
        clear(scope, local.key);
        if (saved) put(scope, reopen(saved, editor.local_id));
        set({ editor, version, stored: saved?.key, status: saved ? "restored" : "ready" });
      } else if (
        local &&
        !saved &&
        sent &&
        local.local_id === (editor.local_id ?? undefined) &&
        submitted === sent.key &&
        local.checkpoint === sent.checkpoint
      ) {
        // The outbox consumed this edit's previous save. Keep the newer
        // words and use the confirmed empty slot for their first autosave.
        props.checkpoint?.(scope, local.checkpoint, undefined);
        set({ editor, version, status: "ready" });
      } else if (saved && !local) {
        put(scope, reopen(saved, editor.local_id));
        set({ editor, version, stored: saved.key, status: "restored" });
      } else if (local && local.key !== saved?.key && local.checkpoint !== saved?.key) {
        if (local.key === local.checkpoint) {
          clear(scope, local.key);
          if (saved) put(scope, reopen(saved, editor.local_id));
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
        // A quick return must see the last confirmed save, not the intermediate
        // version that was still being written when the owner left.
        const pending = writes?.get(scope);
        if (pending) await pending;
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
        const local = currentEdit();
        const request = { ...editor, check_key: local?.checkingSend?.key ?? local?.key };
        let result = await call("inbox.mail_recovery", {
          ...request,
          local_id: local?.local_id,
          resume: !local && !attempt,
        });
        if (!live) return;
        // Once a named edit has left the vault the empty composer belongs
        // to the original slot. Never use a removed draft's version there.
        if (
          local?.local_id &&
          !result.reply &&
          (local.key === result.submitted_key || local.key === local.checkpoint)
        ) {
          // While either read was pending the owner could start a follow-up.
          // Its text must stay in the named slot, never in the original.
          if (currentEdit()?.key === local.key) {
            const original = await call("inbox.mail_recovery", request);
            if (live && currentEdit()?.key === local.key) result = original;
          }
        }
        if (live)
          opened(
            { ...editor, local_id: result.local_id },
            result.version,
            result.reply,
            result.submitted_key,
          );
      } catch {
        if (live) set({ status: "failed" });
      }
    })();
    return () => {
      live = false;
    };
  }, [attempt, token, thread, identity, revision, call, missingSource, scope, writes]);

  const write = async (reply?: UnfinishedReply, discardKey?: string, savingEdit?: Autosave) => {
    const { editor, version } = state;
    if (!editor || !version) return;
    const writing: State = { ...state, status: "writing" };
    set(writing);
    try {
      const result = await call("inbox.keep_mail_reply", { editor, version, reply });
      if (discardKey) {
        clear(scope, discardKey);
        if (editor.local_id) return check();
      }
      props.checkpoint?.(scope, stored, reply?.key);
      if (savingEdit?.onLeave) {
        // Only chain onto a confirmed save. A conflict or lost answer leaves
        // the newer edit in memory for comparison on the next visit.
        const last = savingEdit.onLeave.reply;
        await call("inbox.keep_mail_reply", { editor, version: result.version, reply: last });
        props.checkpoint?.(scope, reply?.key, last?.key);
        return;
      }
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
  const save = useEffectEvent((leaving = false) => {
    const active = saving.current;
    if (active) {
      if (
        leaving &&
        active.key !== editKey &&
        !stale &&
        !missingSource &&
        state.editor?.reply_revision === revision
      )
        active.onLeave = { reply: current };
      return;
    }
    if (!ready) return;
    const edit = { key: editKey };
    saving.current = edit;
    const done = write(current, undefined, edit).finally(() => {
      saving.current = undefined;
      if (writes?.get(scope) === done) writes.delete(scope);
    });
    writes?.set(scope, done);
  });
  useEffect(() => () => save(true), []);
  useEffect(() => {
    if (!ready) return;
    const timer = setTimeout(save, editKey ? 650 : 0);
    return () => clearTimeout(timer);
  }, [ready, editKey]);

  const failed = state.status === "failed";
  function notice() {
    if (view.draft_block === "delivery_pending")
      return t("Check the earlier send before continuing with local drafts.");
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
    choices:
      state.editor &&
      state.version &&
      !conflict &&
      !failed &&
      !pending &&
      !changed &&
      state.status !== "manual" &&
      state.editor.reply_revision === revision &&
      view.draft_block !== "delivery_pending"
        ? {
            editor: state.editor,
            version: state.version,
            reply: current,
            stale,
            select: (editor, version, saved, restored) => {
              // Replace every field, including empty Cc, file choices and undo.
              put(scope, reopen(saved, editor.local_id));
              set({ editor, version, stored: saved.key, status: restored ? "restored" : "ready" });
            },
            check,
            removed: () => {
              if (draft) clear(scope, draft.key);
              check();
            },
          }
        : undefined,
    pending,
    mustCheck,
    blockDiscard: mustCheck && !missingSource,
    conflict,
    guard:
      state.editor && state.version && !conflict
        ? {
            login: state.editor.login,
            version: state.version,
            ...(state.editor.local_id && { local_id: state.editor.local_id }),
          }
        : undefined,
    begin: () => {
      if (draft) put(scope, { ...draft, checkingSend: { key: draft.key, checkpoint: draft.checkpoint } });
      set({ ...state, status: "manual" });
    },
    settled: check,
    discard: (key) => {
      if (key !== draft?.key || pending) return;
      // Even the first write can have committed before its answer was lost.
      // Compare the version before clearing anything in that case.
      if (conflict || !state.version) {
        clear(scope, key);
        check();
      } else void write(undefined, key);
    },
    notice: (current || stored || failed || conflict || mustCheck || state.status === "writing") && (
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
