import type { ChannelMemorySource } from "@/contracts";
import { t } from "@/i18n";
import { Button, Time } from "@/kit";

export function OriginalMessage({ source }: { source: ChannelMemorySource }) {
  return (
    <blockquote className="min-w-0 space-y-1 border-s-2 border-line ps-3 text-sm text-fg2">
      <div className="flex flex-wrap items-baseline gap-x-2 text-xs">
        <span>{source.owner ? t("Owner’s message") : t("Team member’s message")}</span>
        <Time at={source.created_at} />
      </div>
      <p dir="auto" className="whitespace-pre-wrap wrap-anywhere">
        {source.text}
      </p>
    </blockquote>
  );
}

export function SourceChoices({
  sources,
  select,
  cancel,
}: {
  sources: ChannelMemorySource[];
  select: (source: ChannelMemorySource) => void;
  cancel: () => void;
}) {
  return (
    <div className="space-y-2">
      <p className="text-sm text-fg2">
        {t(
          "Choose a recent text message of up to 500 characters from this chat. Team posts and attachments stay out.",
        )}
      </p>
      {sources.length === 0 && <p className="text-sm">{t("No recent messages to choose from.")}</p>}
      <ul className="max-h-72 divide-y divide-line overflow-y-auto">
        {sources.map((source) => (
          <li className="space-y-2 py-2" key={source.reference.message_id}>
            <OriginalMessage source={source} />
            <Button size="sm" onClick={() => select(source)}>
              {t("Review memory")}
            </Button>
          </li>
        ))}
      </ul>
      <Button size="sm" onClick={cancel}>
        {t("Cancel")}
      </Button>
    </div>
  );
}
