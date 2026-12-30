import { ListFilter } from "lucide-react";
import { useLayoutEffect, useRef, useState } from "react";
import type { Connection, Input as Request, Output } from "@/contracts";
import { asError, type EngineError, useCall, useHasAll, useOp, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { Button, Dialog, ErrorNote, Facts, Field, Input, Select } from "@/kit";

const list = "connections.mail_rules";
const folders = "connections.mail_folders";
const review = "connections.mail_rule_review";
const apply = "connections.mail_rule_apply";
type Review = { change: Request<typeof review>; shown: Output<typeof review> };

export function MailFiling({ account }: { account: Connection }) {
  const supported = useHasAll([folders, list, review, apply]);
  const workspace = useWorkspace().id;
  const id = account.account?.id;
  if (
    !supported ||
    !id ||
    workspace !== account.workspace_id ||
    account.orphaned ||
    account.connector !== "mail"
  )
    return null;
  return (
    <FilingControl
      key={JSON.stringify([
        workspace,
        account.id,
        account.updated_at,
        account.label,
        account.config,
        account.account,
        account.belongs_to,
      ])}
      target={{ connection_id: account.id, account_id: id }}
      label={account.label}
    />
  );
}

function FilingControl({ target, label }: { target: Request<typeof list>; label: string }) {
  const [open, setOpen] = useState(false);
  const opener = useRef<HTMLButtonElement>(null);
  return (
    <>
      <Button size="sm" kind="ghost" icon={ListFilter} ref={opener} onClick={() => setOpen(true)}>
        {t("Email filing rules")}
      </Button>
      {open && <Manage target={target} label={label} opener={opener} close={() => setOpen(false)} />}
    </>
  );
}

function Manage({
  target,
  label,
  opener,
  close,
}: {
  target: Request<typeof list>;
  label: string;
  opener: React.RefObject<HTMLButtonElement | null>;
  close: () => void;
}) {
  const call = useCall();
  const rules = useOp(list, target, { topics: ["connections"] });
  const choices = useOp(folders, target, { topics: ["connections"] });
  const [sender, setSender] = useState("");
  const [destination, setDestination] = useState("");
  const [proposed, setProposed] = useState<Review>();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<EngineError>();
  const [notice, setNotice] = useState("");
  const active = useRef<AbortController>(undefined);
  useLayoutEffect(
    () => () => {
      active.current?.abort();
      active.current = undefined;
    },
    [call],
  );
  const available = choices.error ? undefined : choices.data;
  const selected = available?.find((f) => f.id === destination);
  const ready = !!rules.data && !rules.error && !rules.isFetching;
  const stopping = proposed && !proposed.shown.destination;
  const stale =
    !!proposed &&
    (rules.error ||
      proposed.change.revision !== rules.data?.revision ||
      (!stopping && !available?.some((f) => f.id === proposed.shown.destination)));
  const canReview = ready && !!sender.trim() && !!selected && !choices.isFetching;

  async function run(action: (signal: AbortSignal) => Promise<void>) {
    if (active.current) return;
    const controller = new AbortController();
    active.current = controller;
    setBusy(true);
    setError(undefined);
    setNotice("");
    try {
      await action(controller.signal);
    } catch (reason) {
      if (controller.signal.aborted) return;
      setProposed(undefined);
      setError(asError(reason));
      void rules.refetch();
      void choices.refetch();
    } finally {
      if (active.current === controller) {
        active.current = undefined;
        setBusy(false);
      }
    }
  }

  function inspect(match: string, folder: string | null) {
    if (!rules.data || !ready) return;
    const change = { ...target, revision: rules.data.revision, sender: match.trim(), destination: folder };
    void run(async (signal) => {
      const shown = await call(review, change, signal);
      if (!signal.aborted) setProposed({ change, shown });
    });
  }

  function confirm() {
    if (!proposed || stale || !ready) return;
    void run(async (signal) => {
      await call(apply, { change: proposed.change, review: proposed.shown.review }, signal);
      if (signal.aborted) return;
      setProposed(undefined);
      setSender("");
      setDestination("");
      setNotice(stopping ? t("Filing rule stopped.") : t("Filing rule saved."));
      void rules.refetch();
    });
  }

  return (
    <Dialog
      open
      returnTo={opener}
      onOpenChange={(open) => {
        if (!open && !busy) close();
      }}
      title={proposed ? t("Review filing rule") : t("Email filing rules")}
      about={t(
        "Only new incoming email moves on the mail server. Existing mail stays where it is. Chausar keeps its conversation copy.",
      )}
      actions={
        <>
          <Button disabled={busy} onClick={() => (proposed ? setProposed(undefined) : close())}>
            {proposed ? t("Back") : t("Close")}
          </Button>
          {proposed ? (
            <Button
              kind="primary"
              busy={busy}
              disabled={!!stale || !ready || (!stopping && choices.isFetching)}
              onClick={confirm}
            >
              {stopping ? t("Stop filing rule") : t("Save rule")}
            </Button>
          ) : (
            <Button
              kind="primary"
              busy={busy}
              disabled={!canReview}
              onClick={() => canReview && inspect(sender, destination)}
            >
              {t("Review filing rule")}
            </Button>
          )}
        </>
      }
    >
      <div className="space-y-3 wrap-anywhere">
        <Facts
          rows={[
            [
              t("Mailbox"),
              <bdi key="mailbox">
                {label} ({target.account_id})
              </bdi>,
            ],
            [t("Sender or domain"), proposed && <bdi key="match">{proposed.shown.sender}</bdi>],
            [
              t("Current destination"),
              proposed?.shown.previous && <bdi key="old">{proposed.shown.previous}</bdi>,
            ],
            [
              t("Exact destination"),
              proposed?.shown.destination && <bdi key="new">{proposed.shown.destination}</bdi>,
            ],
          ]}
        />
        <p className="text-sm text-fg2">
          {t(
            "An exact address wins. Otherwise the most specific domain wins, including subdomains. The From address can be forged.",
          )}
        </p>
        {error && <ErrorNote error={error} />}
        {notice && <p role="status">{notice}</p>}
        {proposed ? (
          <>
            {stale ? (
              <p role="alert">
                {t("This review is out of date. Close it and check the email before continuing.")}
              </p>
            ) : (
              <p>
                {stopping
                  ? t("Stop this rule for future mail. Other matching rules can still apply.")
                  : t(
                      "Move each matching email from Inbox automatically until you change or stop this rule. Automatic replies and mailing lists are skipped.",
                    )}
              </p>
            )}
          </>
        ) : (
          <>
            {rules.error && <ErrorNote error={rules.error} onRetry={() => void rules.refetch()} />}
            {rules.data && !rules.error && (
              <ul className="space-y-2">
                {rules.data.rules.map((r) => (
                  <li key={r.sender} className="flex flex-wrap items-center gap-2">
                    <span className="min-w-0 flex-1">
                      <bdi>{r.sender}</bdi> → <bdi>{r.destination}</bdi>
                      {(r.needs_review || (available && !available.some((f) => f.id === r.destination))) && (
                        <span className="block text-sm">{t("Check this rule before relying on it.")}</span>
                      )}
                    </span>
                    <Button
                      size="sm"
                      disabled={busy || !ready}
                      onClick={() => {
                        setSender(r.sender);
                        setDestination(r.destination);
                        setNotice("");
                      }}
                    >
                      {t("Change folder")}
                    </Button>
                    <Button size="sm" disabled={busy || !ready} onClick={() => inspect(r.sender, null)}>
                      {t("Stop")}
                    </Button>
                  </li>
                ))}
              </ul>
            )}
            <Field label={t("Sender or domain")}>
              <Input
                value={sender}
                disabled={busy}
                placeholder={t("name@example.com or @example.com")}
                onChange={(e) => setSender(e.target.value)}
              />
            </Field>
            {choices.error ? (
              <ErrorNote error={choices.error} onRetry={() => void choices.refetch()} />
            ) : !available ? (
              <p role="status">{t("Checking folders in this mailbox…")}</p>
            ) : !available.length ? (
              <p role="status">{t("This mailbox has no selectable destination folders.")}</p>
            ) : (
              <Field label={t("Destination folder")}>
                <Select
                  disabled={busy}
                  value={selected?.id}
                  options={available.map((f) => ({ value: f.id, label: f.path.join(" / ") }))}
                  onChange={setDestination}
                />
              </Field>
            )}
          </>
        )}
      </div>
    </Dialog>
  );
}
