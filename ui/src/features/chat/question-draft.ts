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
};

export function questionScope(reader: string, m: Message) {
  return JSON.stringify([reader, m.workspace_id, m.conversation_id, m.id, m.run_id]);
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
    if (drafts.size > 64) drafts.delete(drafts.keys().next().value!);
    return next;
  }, [client, key]);
}
