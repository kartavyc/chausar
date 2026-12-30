import type { Connection, ThreadView } from "@/contracts";
import type { ReplyCc } from "./copies";
import { useState } from "react";
import { store, useStore, type Store } from "@/kit/store";
import { appendWords } from "./dictation";
import type { Picked } from "./files";

export type Draft = {
  local_id?: string;
  name?: string;
  source_draft?: string;
  checkpoint?: string;
  // In memory only. Leaving the thread must not change which edit we check.
  checkingSend?: { key: string; checkpoint?: string };
  cc?: ReplyCc;
  files?: Picked[];
  subject?: string;
  parent?: string;
  text: string;
  key: string;
  revision?: string;
  before?: { text: string; revision?: string; saved?: boolean };
};

export type EditorProps = Omit<ReturnType<typeof useReplyDrafts>, "checkpoint"> &
  Partial<Pick<ReturnType<typeof useReplyDrafts>, "checkpoint">>;

// A label or an internal connection id is not a sending address. When the two
// reads disagree, wait for the current account before reopening private words.
export function replySender(view: ThreadView, accounts: Connection[]) {
  const { thread, reply_copies } = view;
  const account = accounts.find(
    (row) =>
      row.id === thread.connection_id &&
      row.workspace_id === thread.workspace_id &&
      row.connector === thread.channel &&
      row.state === "ready" &&
      !row.orphaned,
  );
  const sender = account?.account?.email;
  if (!sender?.trim() || (reply_copies && reply_copies.sender !== sender)) return;
  return sender;
}

type Replies = Record<string, Draft>;
// Only the owner’s email editor survives leaving Inbox. A new login gets a new engine.
// Keep the words and reviewed file identities out of browser storage and query data.
const sessions = new WeakMap<object, Store<Replies>>();

export function useReplyDrafts(session?: object) {
  const [local] = useState(() => store<Replies>(null, {}));
  let memory = session && sessions.get(session);
  if (!memory && session) {
    memory = store<Replies>(null, {});
    sessions.set(session, memory);
  }
  const current = memory ?? local;
  const drafts = useStore(current);
  const setDrafts = (update: (was: Replies) => Replies) =>
    current.set((was) => {
      const next = update(was);
      if (!session || next === was) return next;
      const ids = Object.keys(next);
      if (ids.length > 32) delete next[ids[0]!];
      return next;
    });
  // Edits replace the body, including when the owner clears it before typing
  // again. Only an explicit copy or a file choice replaces the reviewed fields.
  const put = (id: string, draft: Draft) =>
    setDrafts((was) => {
      const { [id]: previous, ...rest } = was;
      const { files, subject, parent, cc, source_draft, checkpoint, checkingSend, local_id, name } =
        previous ?? {};
      const next = {
        files,
        subject,
        parent,
        cc,
        source_draft,
        checkpoint,
        checkingSend,
        local_id,
        name,
        ...draft,
      };
      if (
        !next.name &&
        !next.text &&
        !next.files?.length &&
        !next.cc &&
        !next.parent &&
        next.subject == null &&
        !next.before
      )
        return rest;
      return { ...rest, [id]: next };
    });
  const append = (id: string, words: string, revision: string) => {
    const key = crypto.randomUUID();
    setDrafts((was) => {
      const { [id]: previous, ...rest } = was;
      return {
        ...rest,
        [id]: {
          ...previous,
          before: undefined,
          key,
          text: appendWords(previous?.text ?? "", words),
          revision: previous?.revision ?? revision,
        },
      };
    });
  };
  const clear = (id: string, key: string) =>
    setDrafts((was) => {
      if (was[id]?.key !== key) return was;
      const next = { ...was };
      delete next[id];
      return next;
    });
  const checkpoint = (id: string, previous?: string, key?: string) =>
    setDrafts((was) => {
      const draft = was[id];
      if (!draft || draft.checkpoint !== previous) return was;
      return { ...was, [id]: { ...draft, checkpoint: key } };
    });
  return { drafts, put, append, clear, checkpoint };
}
