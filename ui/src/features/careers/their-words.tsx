/**
 * Something a person said to the owner directly, kept as a statement first so the record it
 * supports can quote it. Used wherever the owner records a yes, an answer or a choice for them.
 */
import { useState } from "react";
import { useAction } from "@/engine";
import { t } from "@/i18n";
import { Field, Select, Textarea } from "@/kit";

type How = "call" | "chat" | "email";

export function useTheirWords(candidate: string, label = t("Their words")) {
  const [words, setWords] = useState("");
  const [how, setHow] = useState<How>("call");
  const note = useAction("careers.statement_add", { quiet: true });
  const text = words.trim();
  return {
    words: text,
    ready: text.length > 0,
    busy: note.isPending,
    error: note.error,
    reset: () => setWords(""),
    /** Keeps their words and returns what a record quotes them by. */
    keep: async () => {
      const s = await note.mutateAsync({ candidate_id: candidate, kind: how, text });
      return { statement_id: s.id, quote: text };
    },
    fields: (
      <>
        <Field label={t("How they said it")}>
          <Select
            value={how}
            onChange={(v) => setHow(v as How)}
            options={[
              { value: "call", label: t("On a call") },
              { value: "chat", label: t("In a chat") },
              { value: "email", label: t("In an email") },
            ]}
          />
        </Field>
        <Field label={label}>
          <Textarea value={words} onChange={(e) => setWords(e.target.value)} />
        </Field>
      </>
    ),
  };
}

/** A direct answer to the exact version shown. Never pick a yes out of a longer reply. */
export function useTheirYes(candidate: string, bridge = false) {
  const words = useTheirWords(candidate);
  const answer = words.words.toLowerCase().replace(/[.!]$/, "");
  const clear =
    ["yes", "haan", "हाँ"].includes(answer) || (bridge && answer === "yes, submit this application");
  const prompt = bridge
    ? t(
        "Ask if you may send this exact application. Record their full “Yes” or ask them to approve it on their page.",
      )
    : t("Ask them to reply “Yes” to this version. Record their whole reply. If anything changes, ask again.");
  return {
    ...words,
    why: !clear && prompt,
    fields: (
      <>
        <p className="text-sm text-fg2">{prompt}</p>
        {words.fields}
      </>
    ),
  };
}
