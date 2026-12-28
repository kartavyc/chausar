import { useQueryClient } from "@tanstack/react-query";
import { useRef, useState } from "react";
import { asError, useAction, useCurrentServer, useHasAll, useOp, useStatus, useWorkspace } from "@/engine";
import type { LegacyErasureRecord } from "@/engine/ops";
import { t } from "@/i18n";
import { Button, Dialog, ErrorNote, Section, Waiting } from "@/kit";
import { date } from "@/kit/format";
import { SettingTarget } from "./target";

const LIST = "playbooks.list_departing_client_erasures";
const FINISH = "playbooks.finish_departing_client_erasure";

type Issue = "checkpoint" | "retry" | "conflict" | "denied";
type Review = { entry: LegacyErasureRecord; issue?: Issue };

function problem(issue: Issue) {
  switch (issue) {
    case "checkpoint":
      return {
        message: t("The database still needs to finish clearing old copies."),
        recovery: t("Wait for other records to finish loading, then retry database cleanup here."),
      };
    case "conflict":
      return {
        message: t("The engine could no longer verify this record for cleanup."),
        recovery: t(
          "Refresh the list. If the record is missing, review the original erasure approval and issued invoice separately.",
        ),
      };
    case "denied":
      return { message: t("Only the workspace owner can finish this cleanup.") };
    case "retry":
      return {
        message: t("The engine did not confirm cleanup."),
        recovery: t("Retry for this same record when the engine is ready."),
      };
  }
}

export function LegacyErasure({ owner, device }: { owner: boolean; device: string | null }) {
  const supported = useHasAll([LIST, FINISH]);
  const server = useCurrentServer();
  const workspace = useWorkspace();
  const { state } = useStatus();
  // A rejected connection can arrive before the cached owner role is cleared.
  if (!owner || !supported || state === "denied") return null;
  return (
    <OwnerCleanup
      key={JSON.stringify([server.id, server.url, workspace.id, device])}
      online={state === "online"}
    />
  );
}

function OwnerCleanup({ online }: { online: boolean }) {
  const { id, timezone } = useWorkspace();
  const client = useQueryClient();
  const [started, start] = useState(false);
  const [pages, setPages] = useState<(number | null)[]>([null]);
  const [review, setReview] = useState<Review>();
  const [open, setOpen] = useState(false);
  const [result, setResult] = useState<"removed" | "already-gone" | "checkpoint">();
  const intro = useRef<HTMLParagraphElement>(null);
  const returnTo = useRef<HTMLElement | null>(null);
  const submitting = useRef(false);
  const before = pages.at(-1) ?? null;
  const list = useOp(
    LIST,
    { before },
    { enabled: started && online, topics: ["objects", "privacy", "approvals", "money", "links"] },
  );
  const finish = useAction(FINISH, { quiet: true });

  function refresh() {
    setPages([null]);
    void client.invalidateQueries({ queryKey: [LIST, id] });
  }

  function close() {
    if (submitting.current) return;
    if (review?.issue) {
      returnTo.current = intro.current;
      if (review.issue === "conflict" || review.issue === "denied") {
        setReview(undefined);
        refresh();
      }
    } else setReview(undefined);
    setOpen(false);
  }

  async function cleanup() {
    if (!online || !review || submitting.current) return;
    submitting.current = true;
    try {
      const { record, archived_at } = review.entry;
      const { removed } = await finish.mutateAsync({ record, archived_at });
      setResult(removed ? "removed" : review.issue === "checkpoint" ? "checkpoint" : "already-gone");
      returnTo.current = intro.current;
      setOpen(false);
      setReview(undefined);
      refresh();
    } catch (cause) {
      const error = asError(cause);
      const issue =
        error.get("stage") === "checkpoint"
          ? "checkpoint"
          : error.code === "conflict"
            ? "conflict"
            : error.code === "denied" || error.code === "auth_required"
              ? "denied"
              : "retry";
      setReview({ entry: review.entry, issue });
    } finally {
      submitting.current = false;
    }
  }

  function recordLabel(entry: LegacyErasureRecord) {
    const formatted = date(entry.archived_at, { timeZone: timezone, year: true });
    return (
      <>
        <bdi dir="ltr" className="font-mono text-sm wrap-anywhere">
          {entry.record}
        </bdi>
        <p className="text-sm text-fg2">{t("Archived on {date}", { date: formatted })}</p>
      </>
    );
  }

  const next = list.data?.next;
  const retryIssue = review?.issue === "checkpoint" || review?.issue === "retry" ? review.issue : undefined;
  const retry = retryIssue !== undefined;
  const canFinish = !review?.issue || retry;
  return (
    <SettingTarget name="past-erasures" className="mb-10 last:mb-0">
      <Section title={t("Past candidate erasures")}>
        <p ref={intro} tabIndex={-1} className="mb-3 text-sm text-fg2">
          {t(
            "Find archived Job search Desk records left by older erasures in this workspace. Only record IDs and archive dates are shown.",
          )}
        </p>
        {!started && (
          <Button
            disabled={!online}
            onClick={() => {
              intro.current?.focus();
              start(true);
            }}
          >
            {t("Find records")}
          </Button>
        )}
        {started && !online && (
          <p role="status" className="text-sm text-fg2">
            {t("Waiting for the engine to reconnect.")}
          </p>
        )}
        {started && online && (
          <>
            <div role="status" className="text-sm">
              {result === "removed" &&
                t("The archived Desk record was removed and database cleanup is complete.")}
              {result === "already-gone" &&
                t("The archived Desk record was already gone and database cleanup is complete.")}
              {result === "checkpoint" && t("Database cleanup is complete.")}
            </div>
            {retryIssue && !open && (
              <div className="mb-3">
                <ErrorNote
                  error={problem(retryIssue)}
                  action={
                    <Button
                      size="sm"
                      onClick={(e) => {
                        returnTo.current = e.currentTarget;
                        setOpen(true);
                      }}
                    >
                      {t("Resume cleanup")}
                    </Button>
                  }
                />
              </div>
            )}
            {list.error ? (
              <ErrorNote
                error={{ message: t("The engine could not load eligible records.") }}
                onRetry={() => void list.refetch()}
              />
            ) : list.isPending ? (
              <Waiting rows={2} />
            ) : list.data?.records.length ? (
              <ul className="divide-y divide-line">
                {list.data.records.map((entry) => (
                  <li
                    key={entry.record}
                    className="flex flex-wrap items-center justify-between gap-x-4 gap-y-2 py-2"
                  >
                    <div className="min-w-0">{recordLabel(entry)}</div>
                    <Button
                      size="sm"
                      disabled={retry}
                      aria-label={t("Review cleanup for {id}", { id: entry.record })}
                      onClick={(e) => {
                        returnTo.current = e.currentTarget;
                        setResult(undefined);
                        setReview({ entry });
                        setOpen(true);
                      }}
                    >
                      {t("Review cleanup")}
                    </Button>
                  </li>
                ))}
              </ul>
            ) : (
              <p role="status" className="text-sm text-fg2">
                {next != null || pages.length > 1
                  ? t("No eligible records on this page.")
                  : t("No eligible archived Desk records found.")}
              </p>
            )}
            {(pages.length > 1 || next != null) && (
              <div className="mt-2 flex flex-wrap gap-2">
                {pages.length > 1 && (
                  <Button
                    size="sm"
                    onClick={() => {
                      intro.current?.focus();
                      setPages(pages.slice(0, -1));
                    }}
                  >
                    {t("Previous page")}
                  </Button>
                )}
                {next != null && (
                  <Button
                    size="sm"
                    onClick={() => {
                      intro.current?.focus();
                      setPages([...pages, next]);
                    }}
                  >
                    {t("Next page")}
                  </Button>
                )}
              </div>
            )}
          </>
        )}
        {review && open && (
          <Dialog
            open
            onOpenChange={(show) => !show && close()}
            returnTo={returnTo}
            title={t("Finish past erasure?")}
            about={t("This cleanup cannot be undone.")}
            actions={
              <>
                <Button disabled={finish.isPending} onClick={close}>
                  {review.issue === "conflict"
                    ? t("Refresh records")
                    : review.issue
                      ? t("Close")
                      : t("Cancel")}
                </Button>
                {canFinish && (
                  <Button
                    kind="danger"
                    disabled={!online}
                    busy={finish.isPending}
                    onClick={() => void cleanup()}
                  >
                    {review.issue === "checkpoint"
                      ? t("Retry database cleanup")
                      : retry
                        ? t("Retry cleanup")
                        : t("Finish cleanup")}
                  </Button>
                )}
              </>
            }
          >
            <div className="space-y-3 text-sm">
              <div>{recordLabel(review.entry)}</div>
              <p>
                {t(
                  "Cleanup permanently removes this archived Desk record, its change history and its search entry.",
                )}
              </p>
              <p>
                {t(
                  "The issued invoice, billed customer record, original erasure approval and record of the erasure are kept. Contact suppression stays in place to prevent future outreach.",
                )}
              </p>
              <p>{t("Backups made before cleanup may still contain the archived record.")}</p>
              {review.issue && <ErrorNote error={problem(review.issue)} />}
              {!online && <p role="status">{t("Waiting for the engine to reconnect.")}</p>}
            </div>
          </Dialog>
        )}
      </Section>
    </SettingTarget>
  );
}
