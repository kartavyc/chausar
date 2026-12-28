import { useLayoutEffect, useRef, useState } from "react";
import { asError, type EngineError, useCall, useHasAll, useOp, useStatus, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { Button, Dialog, ErrorNote, Facts, Field, Section, Select, Waiting, full, toast } from "@/kit";
import {
  alreadyGranted,
  applyMailReview,
  confirmMail,
  mailboxes,
  mailScope,
  members,
  type Review,
} from "./member-mail-policy";

export function useMemberMailAccess() {
  const me = useOp("people.me", {}, { topics: ["devices", "workspaces"] });
  const online = useStatus().state === "online";
  const supported = useHasAll([
    confirmMail,
    "approvals.mail_confirmation",
    "people.list",
    "connections.list",
    "permissions.save",
    "permissions.remove",
  ]);
  return online && !me.error && me.data?.host_owner === true && supported;
}

export function MemberMailSection() {
  const workspace = useWorkspace();
  const people = useOp("people.list", {}, { topics: ["workspaces"] });
  const accounts = useOp("connections.list", { connector: "mail" });
  const rules = useOp("permissions.list", {});
  const [device, setDevice] = useState<string>();
  const [sender, setSender] = useState<string>();
  const [review, setReview] = useState<Review>();
  const devices = members(people.data ?? []);
  const boxes = mailboxes(workspace.id, accounts.data ?? []);
  const member = devices.find((p) => p.device_id === device);
  const box = boxes.find((b) => JSON.stringify(b) === sender);
  const target = member && box && { device: member.device_id, name: member.name, ...box };
  const duplicate = target && alreadyGranted(rules.data ?? [], workspace.id, target);
  const failed = [people, accounts, rules].find((q) => q.error);
  const refresh = () => {
    void people.refetch();
    void accounts.refetch();
    void rules.refetch();
  };

  return (
    <Section title={t("Member email review")}>
      <p className="max-w-prose text-sm text-fg2">
        {t(
          "Let a member approve individual emails that agents ask to send from one mailbox. Each email still needs review.",
        )}
      </p>
      {failed?.error ? (
        <ErrorNote error={failed.error} onRetry={refresh} />
      ) : !people.data || !accounts.data || !rules.data ? (
        <Waiting rows={2} />
      ) : !devices.length ? (
        <p className="pt-2">{t("Pair a member device with this workspace first.")}</p>
      ) : !boxes.length ? (
        <p className="pt-2">{t("Connect an IMAP and SMTP mailbox that is ready and unassigned.")}</p>
      ) : (
        <div className="grid max-w-lg gap-3 py-3">
          <Field label={t("Member device")}>
            <Select
              value={member?.device_id}
              onChange={setDevice}
              options={devices.map((p) => ({ value: p.device_id, label: `${p.name} · ${p.device_id}` }))}
            />
          </Field>
          <Field label={t("Sending mailbox")}>
            <Select
              value={box && sender}
              onChange={setSender}
              options={boxes.map((b) => ({ value: JSON.stringify(b), label: `${b.address} · ${b.mailbox}` }))}
            />
          </Field>
          {duplicate && <p role="status">{t("This device already has permission for this mailbox.")}</p>}
          <Button
            className="justify-self-start"
            disabled={!target || duplicate || people.isFetching || accounts.isFetching || rules.isFetching}
            onClick={() => target && setReview({ target })}
          >
            {t("Review email access")}
          </Button>
        </div>
      )}
      {rules.data?.map((p) => {
        const scope = mailScope(p);
        if (!scope || p.workspace_id !== workspace.id) return null;
        const device = devices.find((d) => d.device_id === scope.device);
        const available =
          device && boxes.some((b) => b.mailbox === scope.mailbox && b.address === scope.address);
        const reviewer = { ...scope, name: device?.name ?? "" };
        return (
          <div
            key={p.id}
            className="flex flex-wrap items-center justify-between gap-3 border-t border-line py-3"
          >
            <div className="min-w-0">
              <MailDetails target={reviewer} remove={p} />
              {!available && !failed && people.data && accounts.data && (
                <p className="mt-2 text-sm text-fg2">
                  {t("The device or mailbox is unavailable. The rule is still saved.")}
                </p>
              )}
            </div>
            <Button
              size="sm"
              disabled={!!rules.error || rules.isFetching}
              onClick={() => setReview({ target: reviewer, remove: p })}
            >
              {t("Revoke email approvals")}
            </Button>
          </div>
        );
      })}
      {review && <MailReview {...review} refresh={refresh} close={() => setReview(undefined)} />}
    </Section>
  );
}

function MailDetails({ target, remove }: Review) {
  const workspace = useWorkspace();
  return (
    <Facts
      rows={[
        [t("Workspace"), workspace.name],
        [
          t("Member device"),
          <>
            <bdi>{target.name}</bdi> <bdi>{target.device}</bdi>
          </>,
        ],
        [t("Sender address"), <bdi key="address">{target.address}</bdi>],
        [t("Mailbox"), target.mailbox],
        [
          t("Until"),
          remove?.enabled === false
            ? t("Off")
            : remove?.limits.expires_at != null
              ? full(remove.limits.expires_at)
              : t("You take it away"),
        ],
      ]}
    />
  );
}

export function MailReview({
  target,
  remove,
  refresh,
  close,
}: Review & { refresh: () => void; close: () => void }) {
  const workspace = useWorkspace();
  const call = useCall();
  const attempt = useRef<AbortController | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<EngineError>();
  const [stale, setStale] = useState(false);
  useLayoutEffect(() => () => attempt.current?.abort(), [call]);

  async function confirm() {
    if (attempt.current || stale) return;
    const check = new AbortController();
    attempt.current = check;
    const { signal } = check;
    setBusy(true);
    setError(undefined);
    try {
      const applied = await applyMailReview(call, workspace.id, { target, remove }, signal);
      if (!applied && !signal.aborted) {
        setStale(true);
        return;
      }
      if (!signal.aborted) {
        toast({ title: remove ? t("Email review permission removed") : t("Email review permission saved") });
        close();
      }
    } catch (e) {
      if (!signal.aborted) setError(asError(e));
    } finally {
      attempt.current = null;
      if (!signal.aborted) {
        refresh();
        setBusy(false);
      }
    }
  }
  return (
    <Dialog
      open
      onOpenChange={(open) => !open && !busy && close()}
      title={remove ? t("Revoke email approvals?") : t("Allow this device to approve emails?")}
      about={
        remove
          ? t("This removes only the permission shown here. Other permissions still apply.")
          : t(
              "The member can approve emails to anyone, one at a time, with no daily limit. They must be able to see each request and chat with the agent. This permission never allows automatic sending or other approvals.",
            )
      }
      actions={
        <>
          <Button disabled={busy} onClick={close}>
            {t("Cancel")}
          </Button>
          <Button kind={remove ? "danger" : "primary"} busy={busy} disabled={stale} onClick={confirm}>
            {remove ? t("Revoke email approvals") : t("Allow email approvals")}
          </Button>
        </>
      }
    >
      <MailDetails target={target} remove={remove} />
      {stale && (
        <p role="alert">
          {t("Access changed. Close this review and check the device, mailbox and permissions again.")}
        </p>
      )}
      {error && <ErrorNote error={error} />}
    </Dialog>
  );
}
