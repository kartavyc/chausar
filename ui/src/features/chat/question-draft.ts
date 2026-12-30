import { type QueryClient, useQueryClient } from "@tanstack/react-query";
import { useMemo } from "react";
import type { EngineError, Message } from "@/engine";
import { store, type Store } from "@/kit/store";

type Draft = {
  own: string;
  picked: string[];
  sending?: boolean;
  sent?: string;
  error?: EngineError;
  checked?: boolean;
  unverified?: boolean;
};

export function questionScope(reader: string, m: Message) {
  return JSON.stringify([
    reader,
    m.workspace_id,
    m.conversation_id,
    m.id,
    m.run_id,
    m.sender.kind === "agent" ? m.sender.agent_id : null,
  ]);
}

export const emptyAnswer: Draft = { own: "", picked: [] };
export type AnswerDraft = Store<Draft>;

// The query client belongs to one signed-in engine connection. Never put unfinished
// answers in browser storage, query keys, or a different reader's conversation.
const sessions = new WeakMap<QueryClient, Map<string, AnswerDraft>>();

export function useAnswerDraft(key: string) {
  const client = useQueryClient();
  return useMemo(() => {
    let drafts = sessions.get(client);
    if (!drafts) sessions.set(client, (drafts = new Map()));
    const current = drafts.get(key);
    if (current) return current;
    const next = store(null, emptyAnswer);
    drafts.set(key, next);
    // Scrolling through old, answered cards must not evict an unfinished
    // answer or split two mounted views of the same in-flight submission.
    if (drafts.size > 64) {
      for (const [id, draft] of drafts) {
        const value = draft.get();
        if (
          id !== key &&
          !value.own &&
          !value.picked.length &&
          !value.sending &&
          !value.error &&
          !value.unverified
        ) {
          drafts.delete(id);
          break;
        }
      }
    }
    return next;
  }, [client, key]);
}
