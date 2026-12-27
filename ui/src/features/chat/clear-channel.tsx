import { useState } from "react";
import type { Conversation, WorkspacePerson } from "@/contracts";
import { type OpName, useAction, useOp } from "@/engine";
import { t, tn } from "@/i18n";
import { Button, Dialog, ErrorNote, Waiting } from "@/kit";

export const channelClearPreview = "conversations.clear_preview" as OpName;

type CleanupOutcome = "pending" | "deleted" | "archived" | "retained" | "shared" | "failed";
type Cleanup = { provider_id: string; provider: string; outcome: CleanupOutcome };

export type ChannelClearReview = {
  revision: string;
  title: string;
  agents: { id: string; name: string }[];
  readers: WorkspacePerson[];
  pending_invite: boolean;
  messages: number;
  queued: number;
  active: number;
  provider_copies: number;
  cleanup: Cleanup[];
};

export function canClearChannel(chat: Conversation) {
  return chat.kind === "group" && !chat.channel_id && !chat.parent_id && chat.origin !== "history_import";
}

function outcomeWords(outcome: CleanupOutcome) {
  switch (outcome) {
    case "pending":
      return t("Checking provider history");
    case "deleted":
      return t("Provider copy deleted");
    case "archived":
      return t("Provider archived its copy");
    case "retained":
      return t("Provider may still have a copy");
    case "shared":
      return t("Kept because another chat uses this copy");
    case "failed":
      return t("Cleanup failed. The provider may still have a copy.");
  }
}

function CleanupResults({ outcomes }: { outcomes: Cleanup[] }) {
  return (
    <section aria-label={t("Provider history cleanup")} className="space-y-2">
      <h3 className="font-medium">{t("Provider history cleanup")}</h3>
      {outcomes.length ? (
        <ul className="space-y-1 text-sm text-fg2">
          {outcomes.map(({ provider_id, provider, outcome }) => (
            <li key={`${provider_id}:${outcome}`} className="wrap-anywhere">
              <span className="font-medium">{provider}</span> · {outcomeWords(outcome)}
            </li>
          ))}
        </ul>
      ) : (
        <p className="text-sm text-fg2">{t("No provider history cleanup has been recorded.")}</p>
      )}
    </section>
  );
}

export function ClearChannel({
  id,
  initial,
  close,
}: {
  id: string;
  initial: ChannelClearReview;
  close: () => void;
}) {
  const [review, setReview] = useState(initial);
  const [cleared, setCleared] = useState(false);
  const clear = useAction("conversations.clear", { quiet: true, onSuccess: () => setCleared(true) });
  const reload = useAction(channelClearPreview, { quiet: true });
  const latest = useOp(channelClearPreview, { id }, { enabled: cleared, topics: ["jobs"] });
  const results = latest.data as ChannelClearReview | undefined;
  const hasHistory =
    review.messages > 0 || review.queued > 0 || review.active > 0 || review.provider_copies > 0;
  const busy = clear.isPending || reload.isPending;

  return (
    <Dialog
      open
      onOpenChange={(open) => !open && !busy && close()}
      title={cleared ? t("Channel history cleared") : t("Clear channel history?")}
      about={
        cleared
          ? undefined
          : t(
              "This permanently clears the main chat for everyone who can read it. Replies, the work they started, and queued messages stop. The channel, its members, discussions and saved files stay.",
            )
      }
      actions={
        <>
          <Button onClick={close} disabled={busy}>
            {cleared ? t("Done") : t("Cancel")}
          </Button>
          {!cleared && (
            <Button
              kind="danger"
              busy={clear.isPending}
              disabled={!hasHistory || !!clear.error || reload.isPending}
              onClick={() => {
                const input = { id, revision: review.revision };
                clear.mutate(input);
              }}
            >
              {t("Clear channel history")}
            </Button>
          )}
        </>
      }
    >
      <div className="space-y-4">
        <h3 className="font-medium wrap-anywhere">{review.title || t("Team chat")}</h3>
        {cleared ? (
          latest.error ? (
            <ErrorNote error={latest.error} onRetry={() => void latest.refetch()} />
          ) : results ? (
            <CleanupResults outcomes={results.cleanup} />
          ) : (
            <Waiting rows={1} />
          )
        ) : (
          <>
            <dl className="grid grid-cols-[auto_1fr] gap-x-4 gap-y-2 text-sm">
              <dt className="font-medium">{t("People who can read this channel")}</dt>
              <dd className="min-w-0 wrap-anywhere">
                {[t("Owner"), ...review.readers.map((p) => p.name)].join(", ")}
              </dd>
              <dt className="font-medium">{t("Agents")}</dt>
              <dd className="min-w-0 wrap-anywhere">
                {review.agents.map((a) => a.name).join(", ") || t("None")}
              </dd>
              <dt className="font-medium">{t("Messages and work to clear")}</dt>
              <dd className="min-w-0 wrap-anywhere">
                {tn(review.messages, "1 message", "{n} messages")} · {t("{n} queued", { n: review.queued })} ·{" "}
                {t("{n} active", { n: review.active })}
              </dd>
              <dt className="font-medium">{t("Recorded provider sessions")}</dt>
              <dd>{review.provider_copies}</dd>
            </dl>
            {review.pending_invite && (
              <p className="text-sm text-fg2">{t("A workspace invitation is pending.")}</p>
            )}
            <p className="text-sm text-fg2">
              {t("Chausar asks providers to remove their copies. Some providers archive or keep a copy.")}
            </p>
            {clear.error && (
              <ErrorNote
                error={clear.error}
                action={
                  <Button
                    size="sm"
                    busy={reload.isPending}
                    onClick={() =>
                      reload.mutate(
                        { id },
                        {
                          onSuccess: (result) => {
                            setReview(result as ChannelClearReview);
                            clear.reset();
                          },
                        },
                      )
                    }
                  >
                    {t("Review again")}
                  </Button>
                }
              />
            )}
            {reload.error && <ErrorNote error={reload.error} />}
            {!!review.cleanup.length && <CleanupResults outcomes={review.cleanup} />}
          </>
        )}
      </div>
    </Dialog>
  );
}
