import { useState } from "react";
import type { ThreadRow } from "@/contracts";
import { useHasAll, useOp, useWorkspace } from "@/engine";
import { channelName } from "@/features/inbox/channel";
import { t } from "@/i18n";
import { Button, ErrorNote, Field, Input, SearchField, Select, full } from "@/kit";
import { useCan } from "@/shell/role";
import { reportText } from "./report-starters";

const query = { state: "open", limit: 25 } as const;
const maximum = 5;
// Inbox timestamps use the host clock. A paired phone may run a few seconds behind.
const clockToleranceMs = 15_000;

type Message = { id: string; at: number; older: boolean; source: string; preview: string };
type Picked = Message & { heading: string; finding: string; replace?: number };

function plain(value: string, limit: number) {
  const line = value.replace(/[\p{Cc}\p{Bidi_Control}\u2028\u2029]/gu, " ").trim();
  const chars = Array.from(line);
  return chars.length > limit ? chars.slice(0, limit).join("") + "…" : line;
}

// The engine gives us a short preview, not the full conversation. Never infer that
// a message is a request, or copy its author, address, body or internal ID.
export function candidates(
  rows: ThreadRow[],
  workspace: string,
  timeZone: string,
  checkedAt: number,
): Message[] {
  return rows.slice(0, query.limit).flatMap((r) => {
    const at = r.last_inbound_at;
    if (
      r.workspace_id !== workspace ||
      r.state !== "open" ||
      r.group_chat ||
      r.opted_out ||
      r.delivery ||
      r.preview_direction !== "in" ||
      at == null ||
      at !== r.last_message_at ||
      !Number.isSafeInteger(at) ||
      at <= 0 ||
      at > checkedAt + clockToleranceMs
    )
      return [];
    const source = [
      t("Inbox"),
      channelName(r.channel),
      plain(r.subject ?? "", 120) || t("No subject"),
      full(at, { timeZone }),
      timeZone,
    ].join(" · ");
    return [{ id: r.id, at, older: checkedAt - at > 72 * 3600000, source, preview: plain(r.preview, 160) }];
  });
}

function matches(item: Picked, latest?: Message) {
  return latest?.at === item.at && latest.source === item.source && latest.preview === item.preview;
}

// Saved Markdown retains the label used when the line was written.
export function inboxLines(original = "") {
  return original
    .split("\n")
    .flatMap((line, index) =>
      /^- (?:Inbox|इनबॉक्स) · /u.test(line) ? [{ value: String(index), label: line }] : [],
    );
}

// A saved report is plain Markdown. The owner chooses the entire old line to
// replace. Never guess a conversation from its subject or embed a hidden ID.
export function withInbox(body: string, selected: Picked[]) {
  if (!selected.length) return body;
  const lines = body.split("\n");
  const added: string[] = [];
  for (const row of selected) {
    const finding = reportText(row.finding);
    const line = "- " + reportText(row.source) + (finding ? " · " + finding : "");
    if (row.replace === undefined) added.push(line);
    else lines[row.replace] = line;
  }
  // Keep these out of the last outline section (often estimates or open questions).
  const section = added.length ? "## " + selected[0]!.heading + "\n\n" + added.join("\n") : "";
  return [lines.join("\n"), section].filter(Boolean).join("\n\n");
}

export function useReportInbox() {
  const { id, timezone } = useWorkspace();
  const can = useCan();
  const allowed = useHasAll(["inbox.threads"]) && can("inbox.threads");
  const [open, show] = useState(false);
  const [selected, set] = useState<Picked[]>([]);
  const q = useOp("inbox.threads", query, {
    enabled: open && allowed,
    topics: ["inbox_threads", "inbox_outbox", "privacy", "devices", "workspaces"],
  });
  const rows = allowed && open && !q.error && q.data ? candidates(q.data, id, timezone, q.dataUpdatedAt) : [];
  const fresh = (items: Message[]) =>
    selected.every((row) =>
      matches(
        row,
        items.find((item) => item.id === row.id),
      ),
    );
  const stale = !!selected.length && !fresh(rows);
  async function verify() {
    if (!selected.length) return true;
    if (!allowed) return false;
    const result = await q.refetch();
    return (
      !result.error && !!result.data && fresh(candidates(result.data, id, timezone, result.dataUpdatedAt))
    );
  }
  return { open, show, selected, set, allowed, rows, stale, verify, q, timezone };
}

function MessagePreview({ message }: { message: Message }) {
  return (
    <div className="border-l-2 border-line pl-2 text-fg2">
      {message.older && (
        <p className="font-medium">{t("Over three days old. Check if this is still relevant.")}</p>
      )}
      {t("Message preview")} · <bdi>{message.preview || t("No text preview")}</bdi>
    </div>
  );
}

export function ReportInbox({
  inbox,
  original,
}: {
  inbox: ReturnType<typeof useReportInbox>;
  original?: string;
}) {
  const { open, show, selected, set, allowed, rows, q, timezone } = inbox;
  const [filter, search] = useState("");
  if (!allowed && !selected.length)
    return (
      <p className="text-sm text-fg2">
        {t("Inbox access is unavailable here. You can still write the report.")}
      </p>
    );
  if (!open)
    return (
      <div>
        <Button
          size="sm"
          onClick={() => {
            // A previous editor may have left this query in the workspace cache.
            void q.refetch();
            show(true);
          }}
        >
          {t("Check recent Inbox messages")}
        </Button>
      </div>
    );

  const term = filter.trim().toLocaleLowerCase();
  const choices = rows.filter(
    (row) =>
      !selected.some((item) => item.id === row.id) &&
      [row.source, row.preview].some((value) => value.toLocaleLowerCase().includes(term)),
  );
  const previous = inboxLines(original);
  const ready = allowed && !q.error && !!q.data && !q.isFetching;
  return (
    <section aria-label={t("Inbox evidence")} className="min-w-0 space-y-2 border-y border-line py-3 text-sm">
      <div className="flex flex-wrap items-center gap-2">
        <h3 className="font-medium">{t("Inbox evidence")}</h3>
        {allowed && (
          <Button size="sm" busy={q.isFetching} onClick={() => void q.refetch()}>
            {t("Refresh Inbox list")}
          </Button>
        )}
        {!selected.length && (
          <Button size="sm" kind="ghost" onClick={() => show(false)}>
            {t("Hide")}
          </Button>
        )}
      </div>
      <p className="text-fg2">
        {t(
          "See up to five of the 25 most recent open conversations in this workspace. Only direct conversations where the last message came in are shown. This doesn’t sync your accounts.",
        )}
      </p>
      <p>
        {t(
          "Only the channel, subject, date and your note go into the report. Check for private details before saving.",
        )}
      </p>
      {!allowed ? (
        <p role="alert">{t("Inbox access is unavailable here. You can still write the report.")}</p>
      ) : q.error ? (
        <ErrorNote error={q.error} />
      ) : q.isFetching ? (
        <p role="status">{t("Checking Inbox…")}</p>
      ) : (
        !!q.dataUpdatedAt && (
          <p className="text-fg2">
            {t("List checked on {date}", { date: full(q.dataUpdatedAt, { timeZone: timezone }) })}
          </p>
        )
      )}
      {selected.map((row) => {
        const latest = rows.find((item) => item.id === row.id);
        const changed = !matches(row, latest);
        const update = (change: Partial<Picked>) =>
          set(selected.map((item) => (item === row ? { ...row, ...change } : item)));
        return (
          <div key={row.id} className="space-y-2 border-t border-line pt-2 wrap-anywhere">
            <bdi className="font-medium">{row.source}</bdi>
            {ready && changed && (
              <p role="alert" className="rounded-md bg-wait-soft p-2">
                {latest
                  ? t("The message changed. Review the latest one and check your note.")
                  : t(
                      "This conversation is no longer in the list. Remove the copy or refresh to check again.",
                    )}
              </p>
            )}
            {ready && latest && (
              <>
                {changed && <bdi className="block">{latest.source}</bdi>}
                <MessagePreview message={latest} />
                {changed && (
                  <Button size="sm" onClick={() => update(latest)}>
                    {t("Use latest message")}
                  </Button>
                )}
              </>
            )}
            <Field label={t("Report note for {source}", { source: row.source })} optional>
              <Input
                maxLength={500}
                value={row.finding}
                onChange={(e) => update({ finding: e.target.value })}
              />
            </Field>
            {!!previous.length && (
              <Field label={t("Add a line or replace a whole Inbox line")}>
                <Select
                  value={row.replace === undefined ? "add" : String(row.replace)}
                  onChange={(value) => update({ replace: value === "add" ? undefined : Number(value) })}
                  options={[
                    { value: "add", label: t("Add a new line") },
                    ...previous.filter(
                      (line) => !selected.some((p) => p !== row && p.replace === Number(line.value)),
                    ),
                  ]}
                />
              </Field>
            )}
            {row.replace !== undefined && (
              <p>
                {t("Line to replace")} ·{" "}
                <bdi>{previous.find((line) => Number(line.value) === row.replace)?.label}</bdi>
              </p>
            )}
            <Button size="sm" onClick={() => set(selected.filter((item) => item !== row))}>
              {t("Remove from report")}
            </Button>
          </div>
        );
      })}
      {ready &&
        (selected.length >= maximum ? (
          <p role="status">{t("Five messages included. Remove one to choose another.")}</p>
        ) : (
          <>
            <SearchField value={filter} onChange={search} placeholder={t("Filter recent messages")} />
            {!choices.length && <p role="status">{t("No matching incoming messages left in this list.")}</p>}
            <div className="max-h-60 divide-y divide-line overflow-y-auto">
              {choices.slice(0, maximum).map((row) => (
                <div key={row.id} className="space-y-1 py-2 wrap-anywhere">
                  <bdi className="block font-medium">{row.source}</bdi>
                  <MessagePreview message={row} />
                  <Button
                    size="sm"
                    onClick={() => set([...selected, { ...row, finding: "", heading: t("Inbox evidence") }])}
                  >
                    {t("Include source")}
                  </Button>
                </div>
              ))}
            </div>
            {choices.length > maximum && <p>{t("Showing five messages. Filter to find another.")}</p>}
          </>
        ))}
    </section>
  );
}
