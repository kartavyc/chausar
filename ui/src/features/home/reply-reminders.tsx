import { Bell } from "lucide-react";
import type { ThreadRow } from "@/contracts";
import { useHas, useOp } from "@/engine";
import { t } from "@/i18n";
import { List, Row, Section, Time } from "@/kit";
import { go, Link } from "@/shell/router";
import { useMay } from "@/shell/role";

const list = "/inbox?state=reminders";
export function useReplyReminders(now: number) {
  const supported = useHas("inbox.remind");
  const may = useMay("inbox.threads");
  // Sorted on the server. A new date can come due while Home remains open.
  const query = useOp(
    "inbox.threads",
    { reminders: true, limit: 3 },
    { enabled: supported && may, topics: ["inbox", "inbox_threads", "inbox_outbox"] },
  );
  return {
    query,
    items: query.isEnabled
      ? (query.data ?? []).filter((row) => row.remind_at != null && row.remind_at <= now)
      : [],
  };
}

export function ReplyReminders({ items }: { items: ThreadRow[] }) {
  return items.length ? (
    <Section
      title={t("Still waiting for a reply")}
      aside={
        <Link to={list} className="text-accent-text hover:underline">
          {t("All reminders")}
        </Link>
      }
    >
      <List>
        {items.map((row) => (
          <Row
            key={row.id}
            lead={<Bell size={16} className="text-mute" />}
            title={row.person_name || row.subject || row.external_thread}
            sub={row.channel}
            meta={row.remind_at != null && <Time at={row.remind_at} />}
            onOpen={() => go(list + "&t=" + encodeURIComponent(row.id))}
          />
        ))}
      </List>
    </Section>
  ) : null;
}
