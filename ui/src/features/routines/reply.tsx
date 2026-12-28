import { useState } from "react";
import type {
  RoutineLog,
  RoutineReplyReview,
  RoutineReplyTarget,
  RoutineRow,
  RoutineTelegram,
} from "@/contracts";
import { asError, type EngineError, useCall, useHasAll, useOp, useStatus, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { Button, Dialog, ErrorNote, Facts, Field, Select, Switch } from "@/kit";
import { canOpen, openPanel } from "@/shell/panel";
import { Link } from "@/shell/router";

const topics = ["inbox", "inbox_threads", "connections"];
/** Apps Inbox can send a one-to-one reply through. The engine checks the address again. */
const apps = {
  telegram: { name: "Telegram", direct: () => true },
  slack: { name: "Slack", direct: (address: string) => /^D[A-Z0-9]+$/.test(address) },
  whatsapp: { name: "WhatsApp", direct: (address: string) => /^\+\d+$/.test(address) },
};
type App = keyof typeof apps;
const appOf = (destination: (RoutineTelegram & { app?: App | null }) | null | undefined): App =>
  destination?.app ?? "telegram";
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
  const app = apps[appOf(target.destination)].name;
  return (
    <Facts
      rows={[
        [t("From"), [target.handle, target.account_id].filter(Boolean).join(" · ")],
        [
          t("{app} recipient", { app }),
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
  const [app, pick] = useState<App>(appOf(r?.telegram_reply));
  const { name, direct } = apps[app];
  const picking = available && eligible && enabled;
  const list = useOp("inbox.threads", { channel: app, limit: 500 }, { enabled: picking, topics });
  const choices = (picking ? (list.data ?? []) : []).filter(
    (x) =>
      x.state !== "closed" &&
      !x.group_chat &&
      x.connection_id &&
      x.last_inbound_at != null &&
      !x.opted_out &&
      direct(x.external_thread),
  );
  const address = useOp("routines.reply_target", { id }, { enabled: picking && !!id, topics });
  const current =
    !address.error && address.data?.destination?.thread_id === id && appOf(address.data.destination) === app
      ? address.data
      : undefined;
  const stale = original && current && original.route !== current.destination.route;
  const ready = picking && current && !stale && !address.isFetching;
  const problem =
    enabled && !ready
      ? t("Choose a linked {app} conversation or turn off sharing.", { app: name })
      : undefined;
  const field = available && (eligible || enabled) && (
    <div className="space-y-2">
      <Switch checked={enabled} onChange={enable} label={t("Review final replies for a linked app")} />
      {picking && (
        <>
          <Field label={t("Messaging app")}>
            <Select
              value={app}
              onChange={(value) => {
                // A choice made for one app never carries over to another.
                pick(value as App);
                choose("");
                preserve(undefined);
              }}
              options={Object.entries(apps).map(([value, x]) => ({ value, label: x.name }))}
            />
          </Field>
          <Field
            label={t("Direct {app} conversation", { app: name })}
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
            !id && (
              <p role="status">
                {t("Connect {app} and open a direct message in Inbox first.", { app: name })}
              </p>
            )
          )}
          {app === "whatsapp" && (
            <p>{t("WhatsApp accepts this reply only within 24 hours of their last message.")}</p>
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
  const app = apps[appOf(r.telegram_reply)].name;
  const receipt = error?.get("receipt_id");
  const uncertain = error?.code === "uncertain";
  async function submit() {
    if (busy || uncertain || outcome) return;
    wait(true);
    fail(undefined);
    try {
      if (review) {
        const sent = await call("routines.send_reply", review);
        setOutcome(sent.state === "queued" ? t("Queued in Inbox") : t("Sent to {app}", { app }));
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
          {t("Review {app} reply", { app })}
        </Button>
      )}
      {review && (
        <Dialog
          open
          title={t("Send this final reply to {app}?", { app })}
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
                {t("Send to {app}", { app })}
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
