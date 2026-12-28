import type { RevisionBrief } from "@/contracts";
import { t } from "@/i18n";
import { reviewPrompt, type Selection } from "./revision";
import { OriginalAgent } from "./revision-request";

export function Preview({
  scope,
  reviewed,
}: {
  scope: Selection;
  reviewed?: { brief: RevisionBrief; chat: string };
}) {
  const context = reviewed?.brief.context ?? scope.context;
  const { request, cards, comments } = context;
  return (
    <>
      {reviewed ? (
        <OriginalAgent agent={reviewed.brief.agent_id} chat={reviewed.chat} />
      ) : (
        <p>
          {t(
            "Your lead agent gets the items below plus its profile, standing instructions and basic workspace details such as name, currency, language and time zone. This run is saved. It has no tools.",
          )}
        </p>
      )}
      <p className="text-sm text-fg2">
        {t(
          "Record rows and filters are excluded. Remove any private details in the text before sending. Your usual AI charges may apply.",
        )}
      </p>
      {request && <p className="whitespace-pre-wrap rounded-lg bg-wash p-3">{request}</p>}
      {cards.map((c) => (
        <div key={c.card} className="rounded-lg border border-line p-3">
          <p className="font-medium">
            {t("Card {n}", { n: c.card })} · {c.title}
          </p>
          <p className="text-sm text-fg2">
            {c.kind} {c.width && c.height && " · " + c.width + " × " + c.height}
          </p>
          {c.note && <p className="whitespace-pre-wrap">{c.note}</p>}
        </div>
      ))}
      {comments.map((c, i) => (
        <p key={i} className="whitespace-pre-wrap border-l-2 border-line pl-3">
          {c.card ? t("Card {n}", { n: c.card }) : t("Comment")} · {c.text}
        </p>
      ))}
      <details>
        <summary className="cursor-pointer text-sm">{t("Exact request and selected data")}</summary>
        <pre
          dir="auto"
          className="max-h-56 overflow-auto whitespace-pre-wrap wrap-anywhere rounded-lg bg-wash p-3 text-sm"
        >
          {reviewed?.brief.instructions ?? reviewPrompt}
          {"\n\n"}
          {JSON.stringify(context, null, 2)}
        </pre>
      </details>
    </>
  );
}
