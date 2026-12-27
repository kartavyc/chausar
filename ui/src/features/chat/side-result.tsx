import { type Part, useOp } from "@/engine";
import { t } from "@/i18n";
import { useMay } from "@/shell/role";
import { Link } from "@/shell/router";

export function isSideResult(part: Part): boolean {
  return part.type === "card" && String(part.kind) === "side_result";
}

export function SideResult({ id }: { id: string }) {
  const may = useMay("messages.side_result");
  const { data: result, error } = useOp(
    "messages.side_result",
    { id },
    { enabled: may, topics: ["messages", "conversations", "agents", "devices"] },
  );
  if (!may || error || result === null)
    return <p className="text-sm text-mute">{t("This side result is unavailable.")}</p>;
  if (!result) return null;
  return (
    <div className="my-2 rounded-md border border-line bg-surface p-3">
      <p className="mb-1 text-sm font-medium text-fg2">{t("Result from a side chat")}</p>
      <p data-find-text="" dir="auto" className="text-read whitespace-pre-wrap wrap-anywhere">
        {result.text}
      </p>
      <Link
        className="mt-2 inline-block text-sm text-accent-strong underline"
        to={`/chat/${result.conversation_id}?message=${encodeURIComponent(result.message_id)}`}
      >
        {t("Open original reply")}
      </Link>
    </div>
  );
}
