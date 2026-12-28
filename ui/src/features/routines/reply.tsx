import { useState } from "react";
import type { RoutineLog, RoutineReplyReview, RoutineReplyTarget, RoutineRow } from "@/contracts";
import { asError, type EngineError, useCall, useHasAll, useOp, useStatus, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { Button, Dialog, ErrorNote, Facts, Field, Select, Switch } from "@/kit";
import { canOpen, openPanel } from "@/shell/panel";
import { Link } from "@/shell/router";

const topics = ["inbox", "inbox_threads", "connections"];
function useAvailable() {
  const me = useOp("people.me", {}, { topics: ["devices", "workspaces"] });
  const supported = useHasAll([
    "routines.reply_target",
    "routines.review_reply",
    "routines.send_reply",
    "inbox.threads",
    "inbox.send",
  ]);
  return supported && !me.error && me.data?.host_owner === true;
}

function Address({ target }: { target: RoutineReplyTarget }) {
  return (
    <Facts
      rows={[
        [t("From"), [target.handle, target.account_id].filter(Boolean).join(" · ")],
        [
          t("Telegram recipient"),
          <>
            <bdi>{target.name}</bdi>
            {target.name && " · "}
            <bdi>{target.recipient}</bdi>
          </>,
        ],
      ]}
    />
  );
}

export function useRoutineReply(r: RoutineRow | undefined, eligible: boolean) {
  const available = useAvailable();
  const [enabled, enable] = useState(!!r?.telegram_reply);
  const [id, choose] = useState(r?.telegram_reply?.thread_id ?? "");
  const [original, preserve] = useState(r?.telegram_reply);
  const picking = available && eligible && enabled;
  const list = useOp("inbox.threads", { channel: "telegram", limit: 500 }, { enabled: picking, topics });
  const choices = (picking ? (list.data ?? []) : []).filter(
    (x) =>
      x.state !== "closed" && !x.group_chat && x.connection_id && x.last_inbound_at != null && !x.opted_out,
  );
  const address = useOp("routines.reply_target", { id }, { enabled: picking && !!id, topics });
  const current = !address.error && address.data?.destination?.thread_id === id ? address.data : undefined;
  const stale = original && current && original.route !== current.destination.route;
  const ready = picking && current && !stale && !address.isFetching;
  const problem =
    enabled && !ready ? t("Choose a linked Telegram conversation or turn off sharing.") : undefined;
  const field = available && (eligible || enabled) && (
    <div className="space-y-2">
      <Switch checked={enabled} onChange={enable} label={t("Review final replies for Telegram")} />
      {picking && (
        <>
          <Field
            label={t("Direct Telegram conversation")}
            hint={t("After each run, review the final reply in History. Nothing is sent until you confirm.")}
          >
            <Select
              value={id || "none"}
              onChange={(value) => {
                choose(value === "none" ? "" : value);
                preserve(undefined);
              }}
              options={[
                { value: "none", label: t("Choose a conversation") },
                ...(id && !choices.some((x) => x.id === id)
                  ? [{ value: id, label: t("Unavailable"), disabled: true }]
                  : []),
                ...choices.map((x) => ({
                  value: x.id,
                  label: [x.person_name, x.external_thread].filter(Boolean).join(" · "),
                })),
              ]}
            />
          </Field>
          {list.error ? (
            <ErrorNote error={list.error} />
          ) : (
            list.data &&
            !choices.length &&
            !id && <p role="status">{t("Connect Telegram and open a direct message in Inbox first.")}</p>
          )}
          {address.error && id && <ErrorNote error={address.error} />}
          {current && <Address target={current} />}
          {stale && (
            <p role="alert">{t("The account or recipient changed. Clear the selection and choose again.")}</p>
          )}
        </>
      )}
    </div>
  );
  return { field, problem, destination: ready ? current?.destination : undefined };
}

export function canReviewReply(r: RoutineRow, log: RoutineLog) {
  return (
    !!r.telegram_reply &&
    r.state !== "paused" &&
    r.state !== "removed" &&
    log.outcome === "done" &&
    !!log.run_id &&
    !!log.thread_id &&
    !log.recovery &&
    (log.source === "schedule" || log.source === "manual") &&
    log.provenance?.reply_hash === r.hash
  );
}

export function RoutineReply({ r, runId }: { r: RoutineRow; runId: string }) {
  const available = useAvailable();
  const workspace = useWorkspace();
  const online = useStatus().state === "online";
  if (!available || workspace.id !== r.workspace_id || !online || !r.telegram_reply) return null;
  return <Review key={JSON.stringify([workspace.id, r.revision, runId])} r={r} runId={runId} />;
}

function Review({ r, runId }: { r: RoutineRow; runId: string }) {
  const call = useCall();
  const [review, show] = useState<RoutineReplyReview>();
  const [error, fail] = useState<EngineError>();
  const [busy, wait] = useState(false);
  const [outcome, setOutcome] = useState<string>();
  const receipt = error?.get("receipt_id");
  const uncertain = error?.code === "uncertain";
  async function submit() {
    if (busy || uncertain || outcome) return;
    wait(true);
    fail(undefined);
    try {
      if (review) {
        const sent = await call("routines.send_reply", review);
        setOutcome(sent.state === "queued" ? t("Queued in Inbox") : t("Sent to Telegram"));
        show(undefined);
      } else {
        show(await call("routines.review_reply", { run_id: runId, expected: r.revision }));
      }
    } catch (e) {
      fail(asError(e));
      show(undefined);
    } finally {
      wait(false);
    }
  }
  return (
    <>
      {!outcome && !uncertain && !review && (
        <Button size="sm" busy={busy} onClick={() => void submit()}>
          {t("Review Telegram reply")}
        </Button>
      )}
      {review && (
        <Dialog
          open
          title={t("Send this final reply to Telegram?")}
          onOpenChange={(open) => {
            if (!open && !busy) show(undefined);
          }}
          about={t("Check the recipient. Cancel if the reply contains private details.")}
          actions={
            <>
              <Button disabled={busy} onClick={() => show(undefined)}>
                {t("Cancel")}
              </Button>
              <Button kind="primary" busy={busy} onClick={() => void submit()}>
                {t("Send to Telegram")}
              </Button>
            </>
          }
        >
          <Address target={review.target} />
          <p dir="auto" className="mt-3 whitespace-pre-wrap wrap-anywhere">
            {review.text}
          </p>
        </Dialog>
      )}
      {error && (
        <ErrorNote
          error={error}
          action={
            receipt && canOpen("receipt") ? (
              <Button size="sm" onClick={() => openPanel("receipt", receipt)}>
                {t("View receipt")}
              </Button>
            ) : undefined
          }
        />
      )}
      {outcome && <span role="status">{outcome}</span>}
      {(outcome || uncertain) && (
        <Link
          className="text-sm text-link hover:underline"
          to={`/inbox?t=${encodeURIComponent(r.telegram_reply!.thread_id)}`}
        >
          {t("Check in Inbox")}
        </Link>
      )}
    </>
  );
}
