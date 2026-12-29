import type { ReplyCc } from "./copies";
import { useState } from "react";
import { appendWords } from "./dictation";
import type { Picked } from "./files";

type Draft = {
  cc?: ReplyCc;
  files?: Picked[];
  subject?: string;
  parent?: string;
  text: string;
  key: string;
  revision?: string;
  before?: { text: string; revision?: string; saved?: boolean };
};

export type EditorProps = ReturnType<typeof useReplyDrafts>;

export function useReplyDrafts() {
  const [drafts, setDrafts] = useState<Record<string, Draft>>({});
  // Edits replace the body, including when the owner clears it before typing
  // again. Only an explicit copy or a file choice replaces the reviewed fields.
  const put = (id: string, draft: Draft) =>
    setDrafts((was) => {
      const { files, subject, parent, cc } = was[id] ?? {};
      return { ...was, [id]: { files, subject, parent, cc, ...draft } };
    });
  const append = (id: string, words: string, revision: string) => {
    const key = crypto.randomUUID();
    setDrafts((was) => {
      const previous = was[id];
      return {
        ...was,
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
  return { drafts, put, append, clear };
}
