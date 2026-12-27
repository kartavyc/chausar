/** Ask for a dashboard in words, or change one in words. An agent drafts it; the engine runs every widget first. */
import { type FormEvent, type RefObject, useState } from "react";
import { useAction, useHasAll } from "@/engine";
import { useOfferDraft } from "@/features/chat/draft-offer";
import { t } from "@/i18n";
import { Button, Dialog, ErrorNote, Field, Textarea, toast } from "@/kit";
import { useCan } from "@/shell/role";
import { go } from "@/shell/router";

const CHAT_OPS = ["conversations.create", "messages.send", "dashboards.save"] as const;
const EXAMPLES = [
  "Money owed to me by how late it is, and what I spent this month",
  "Total leads and a chart by source",
];

function useDraft(then?: () => void) {
  const draft = useAction("dashboards.draft", { quiet: true });
  return {
    isPending: draft.isPending,
    error: draft.error,
    submit: (input: Parameters<typeof draft.mutate>[0]) =>
      draft.mutate(input, {
        onSuccess: (r) => {
          if (r.left_out.length)
            toast(t("Left out because they did not work: {list}", { list: r.left_out.join(", ") }));
          then?.();
          go(`/dashboards/${r.dashboard.id}`);
        },
      }),
  };
}

/** The box on the list page. */
export function AskBox({ field }: { field: RefObject<HTMLTextAreaElement | null> }) {
  const [prompt, setPrompt] = useState("");
  const can = useCan();
  const may = can("dashboards.draft");
  const offer = useOfferDraft("new");
  const chat = useHasAll(CHAT_OPS) && CHAT_OPS.every(can);
  const draft = useDraft(() => setPrompt(""));
  const submit = (e: FormEvent) => {
    e.preventDefault();
    if (prompt.trim() && !draft.isPending && may) draft.submit({ prompt: prompt.trim() });
  };
  return (
    <form
      onSubmit={submit}
      className="mb-6 flex flex-wrap items-end gap-3 rounded-xl border border-line bg-surface p-4"
      aria-label={t("Ask for a dashboard")}
    >
      <Field className="min-w-0 flex-auto basis-72" label={t("Ask for a dashboard in words")}>
        <Textarea
          ref={field}
          value={prompt}
          disabled={draft.isPending}
          onChange={(e) => setPrompt(e.target.value)}
          rows={2}
        />
      </Field>
      <Button
        kind="plain"
        type="submit"
        className="self-end"
        busy={draft.isPending}
        why={
          (!may && t("Only people who can make dashboards can do this")) ||
          (!prompt.trim() && t("Write what you want to see first"))
        }
      >
        {t("Draft it")}
      </Button>
      {chat && (
        <Button
          disabled={draft.isPending}
          why={!prompt.trim() && t("Write what you want to see first")}
          onClick={() => {
            offer(t("Create a dashboard from this workspace’s records.") + "\n\n" + prompt.trim());
            go("/chat/new");
          }}
        >
          {t("Open in new chat")}
        </Button>
      )}
      {!prompt && (
        <div
          className="flex w-full flex-wrap gap-x-4 gap-y-2 text-sm"
          role="group"
          aria-label={t("Example requests")}
        >
          {EXAMPLES.map((example) => (
            <button
              key={example}
              type="button"
              className="min-h-7 text-left text-link hover:underline"
              onClick={() => {
                setPrompt(t(example));
                field.current?.focus();
              }}
            >
              {t(example)}
            </button>
          ))}
        </div>
      )}
      <p className="w-full text-sm text-mute">
        {t("Choose “Draft it” to send your request to your AI and save the dashboard here.")}
        {chat && " " + t("In chat, you can review the request before sending it and ask for changes later.")}
      </p>
      {draft.error && <ErrorNote error={draft.error} />}
    </form>
  );
}

/** Change this dashboard by saying how. */
export function ChangeInWords({ id, close }: { id: string; close: () => void }) {
  const [prompt, setPrompt] = useState("");
  const draft = useDraft(close);
  return (
    <Dialog
      open
      onOpenChange={(o) => !o && close()}
      title={t("Change this dashboard in words")}
      about={t(
        "This sends the whole layout, including notes, chart filters and record field names, to your AI. It saves the revised dashboard automatically. You can restore the earlier version.",
      )}
      actions={
        <>
          <Button onClick={close}>{t("Cancel")}</Button>
          <Button
            kind="primary"
            busy={draft.isPending}
            why={!prompt.trim() && t("Write what you want changed first")}
            onClick={() => draft.submit({ prompt: prompt.trim(), id })}
          >
            {t("Make the change")}
          </Button>
        </>
      }
    >
      <Field label={t("What should change")}>
        <Textarea value={prompt} onChange={(e) => setPrompt(e.target.value)} rows={3} />
      </Field>
      {draft.error && <ErrorNote error={draft.error} />}
    </Dialog>
  );
}
