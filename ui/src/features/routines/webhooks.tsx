import { ArrowRight, ChevronRight, Webhook } from "lucide-react";
import { useState } from "react";
import type { HookCheck, WebRoutine, WebRoutineDraft } from "@/contracts";
import { useCurrentServer, useOp, useAction } from "@/engine";
import { hookExample } from "@/features/workflows/hook-example";
import { HookFilters } from "@/features/workflows/hook-filters";
import { HookSecret, HookValue } from "@/features/workflows/hook-secret";
import { useNames } from "@/features/workflows/names";
import { language, t } from "@/i18n";
import {
  Button,
  CopyButton,
  Dialog,
  Empty,
  Field,
  Input,
  List,
  Load,
  Row,
  Select,
  Status,
  Textarea,
  Time,
} from "@/kit";
import { go, useQueryValue } from "@/shell/router";
import { useOwner } from "@/shell/role";
import { WebhookAccess } from "./webhook-access";
import { WebhookPreview } from "./webhook-preview";

const listening = () => (language() === "hi" ? t("Listening for events") : t("Listening"));

function Edit({
  row,
  onClose,
  onSaved,
}: {
  row?: WebRoutine;
  onClose: () => void;
  onSaved: (r: WebRoutine) => void;
}) {
  const names = useNames();
  const save = useAction("routines.webhook_draft");
  const [d, set] = useState<WebRoutineDraft>(
    row?.draft ?? { title: "", prompt: "", agent_id: "", only: [], check: "secret" },
  );
  const id = d.agent_id || names.team[0]?.id || "";
  const rules = d.only ?? [];
  const invalid = !hookExample(rules);
  const why =
    !d.title.trim() || !d.prompt.trim()
      ? t("Add a name and instructions.")
      : !names.team.some((a) => a.id === id)
        ? t("Choose an agent.")
        : invalid
          ? t("Use separate fields and enter a value for each filter.")
          : undefined;
  return (
    <Dialog
      open
      onOpenChange={(o) => !o && !save.isPending && onClose()}
      title={row ? t("Change this routine") : t("Start from another app")}
      actions={
        <>
          <Button disabled={save.isPending} onClick={onClose}>
            {t("Cancel")}
          </Button>
          <Button
            kind="primary"
            why={why}
            busy={save.isPending}
            onClick={() => save.mutate({ ...d, agent_id: id }, { onSuccess: onSaved })}
          >
            {t("Save draft")}
          </Button>
        </>
      }
    >
      <div className="flex flex-col gap-4">
        <Field label={t("Routine name")}>
          <Input
            value={d.title}
            onChange={(e) => set({ ...d, title: e.target.value })}
            placeholder={t("Review new enquiries")}
          />
        </Field>
        <Field label={t("Who handles it")}>
          <Select
            value={id}
            options={names.team.map((a) => ({ value: a.id, label: a.name }))}
            onChange={(agent_id) => set({ ...d, agent_id })}
          />
        </Field>
        <Field
          label={t("What should the agent do?")}
          hint={t("The AI receives the full event, even with filters. Keep passwords and keys out of it.")}
        >
          <Textarea
            rows={3}
            value={d.prompt}
            onChange={(e) => set({ ...d, prompt: e.target.value })}
            placeholder={t("Summarise the enquiry and draft a reply with two questions.")}
          />
        </Field>
        <HookFilters rules={rules} change={(only) => set({ ...d, only })} />
        <Field label={t("How does the app confirm its identity?")}>
          <Select<HookCheck>
            value={d.check ?? "secret"}
            options={[
              { value: "secret", label: t("Sends the secret"), hint: "Authorization: Bearer" },
              { value: "signature", label: t("Signs each call"), hint: "X-Chausar-Signature" },
              { value: "body_signature", label: t("Signs the content"), hint: "X-Hub-Signature-256" },
            ]}
            onChange={(check) => set({ ...d, check })}
          />
        </Field>
        <p className="text-sm text-mute">
          {row?.enabled
            ? t("The current version keeps running until you publish this change.")
            : t("You can review the address and instructions before switching it on.")}
        </p>
      </div>
    </Dialog>
  );
}

function Setup({
  row,
  onClose,
  edit,
  refresh,
}: {
  row: WebRoutine;
  onClose: () => void;
  edit: () => void;
  refresh: () => void;
}) {
  const names = useNames();
  const server = useCurrentServer();
  const owner = useOwner();
  const publish = useAction("workflows.publish");
  const pause = useAction("workflows.pause");
  const [busy, setBusy] = useState(false);
  const url = new URL(row.path, server.url || window.location.origin);
  const local = ["localhost", "127.0.0.1", "[::1]"].includes(url.hostname);
  const changing = busy || publish.isPending || pause.isPending;
  const { draft: d } = row;
  const available = Boolean(names.team.some((a) => a.id === d.agent_id));
  const auth =
    d.check === "signature"
      ? "X-Chausar-Signature: t=…,v1=…"
      : d.check === "body_signature"
        ? "X-Hub-Signature-256: sha256=…"
        : "Authorization: Bearer …";
  const example = hookExample(d.only ?? [], d.check);
  const live = row.enabled && !row.unpublished;
  const [proposal, setProposal] = useQueryValue("proposal");
  // The parent remounts this review when the definition changes. Getting a
  // secret or publishing advances the revision without changing the draft.
  const [openedRevision] = useState(d.revision);
  if (proposal && proposal !== String(openedRevision)) {
    return (
      <Dialog
        open
        title={t("This routine has changed")}
        onOpenChange={(open) => !open && onClose()}
        actions={
          <>
            <Button onClick={onClose}>{t("Close")}</Button>
            <Button kind="primary" onClick={() => setProposal(String(openedRevision))}>
              {t("Review latest draft")}
            </Button>
          </>
        }
      >
        {t("The draft in this message is out of date. Check the latest changes before publishing.")}
      </Dialog>
    );
  }
  return (
    <Dialog
      open
      onOpenChange={(o) => !o && !changing && onClose()}
      title={d.title}
      actions={
        <>
          <Button disabled={changing} onClick={onClose}>
            {t("Close")}
          </Button>
          {owner && (
            <Button disabled={changing} onClick={edit}>
              {t("Edit")}
            </Button>
          )}
          {owner && row.enabled && (
            <Button
              busy={pause.isPending}
              disabled={busy || publish.isPending}
              onClick={() => pause.mutate({ id: row.id, revision: d.revision }, { onSuccess: refresh })}
            >
              {t("Pause")}
            </Button>
          )}
          {owner && !live && (
            <Button
              kind="primary"
              busy={publish.isPending}
              disabled={busy || pause.isPending}
              why={
                !available
                  ? t("Choose an agent.")
                  : !row.configured
                    ? t("Get the secret for the sending app first.")
                    : undefined
              }
              onClick={() => publish.mutate({ id: row.id, hash: row.hash }, { onSuccess: refresh })}
            >
              {row.unpublished ? t("Publish changes") : t("Switch on")}
            </Button>
          )}
        </>
      }
    >
      <div className="flex flex-col gap-4">
        <div className="flex flex-wrap items-center gap-2">
          <Status tone={live ? "done" : "quiet"}>
            {live ? listening() : row.enabled ? t("Earlier version is live") : t("Off")}
          </Status>
          {row.last_at && (
            <span className="text-sm text-mute">
              {t("Last event")} <Time at={row.last_at} />
            </span>
          )}
        </div>
        {row.enabled && row.unpublished && (
          <p className="text-sm">{t("The current version keeps running until you publish this change.")}</p>
        )}
        <div className="rounded-xl border border-line p-4">
          <div className="flex items-center gap-2 text-sm font-medium">
            <Webhook size={15} />
            {t("Matching event")}
            <ArrowRight size={14} />
            {names.agent(d.agent_id) ?? t("Agent unavailable")}
          </div>
          <p className="my-2 whitespace-pre-wrap break-words">{d.prompt}</p>
          {d.only?.length ? (
            <>
              <p className="text-sm text-mute">{t("Match all of these exactly")}</p>
              {d.only.map((r) => (
                <code className="block break-all text-sm" key={r.path}>
                  {r.path} = {JSON.stringify(r.equals)}
                </code>
              ))}
            </>
          ) : (
            <span className="text-sm text-mute">{t("All verified events can start this routine.")}</span>
          )}
          <p className="mt-3 text-sm text-mute">
            {t("The AI receives the full event for each match. Your AI plan and approval rules apply.")}
          </p>
        </div>
        {owner && <WebhookPreview draft={d} example={example} />}
        <div className="flex flex-col gap-2">
          <HookValue label={t("Send events here")} value={url.href} />
          {local && (
            <p className="text-sm text-mute">
              {t("Only apps on this computer can reach this address. Keep Chausar running.")}
            </p>
          )}
          <code className="break-all text-sm">{auth}</code>
          {owner && d.revision != null && (
            <HookSecret
              workflow={row.id}
              node="incoming_event"
              revision={d.revision}
              configured={row.configured}
              disabled={publish.isPending || pause.isPending}
              onBusy={setBusy}
              refresh={refresh}
            />
          )}
        </div>
        {owner && (
          <WebhookAccess
            key={row.id + ":" + d.revision}
            id={row.id}
            agents={names.team.filter((a) => a.state === "active")}
            ready={live && row.configured}
            disabled={changing}
          />
        )}
        <details className="text-sm">
          <summary className="cursor-pointer">{t("Example request")}</summary>
          <p className="mt-2 text-mute">
            {t("Send JSON with POST. Use the same Idempotency-Key for every retry of one event.")}
          </p>
          {d.check === "signature" && (
            <p>
              {t(
                "Sign the Unix time in seconds, a dot and the exact body with HMAC-SHA256. Use the hex result within five minutes.",
              )}
            </p>
          )}
          {d.check === "body_signature" && (
            <p>{t("Sign the exact body with HMAC-SHA256 and use the hex result.")}</p>
          )}
          <pre className="mt-2 overflow-auto rounded-lg bg-inner p-3">{example}</pre>
          {example && <CopyButton label={t("Copy example")} text={example} />}
        </details>
        <Button
          className="self-start"
          size="sm"
          icon={ChevronRight}
          onClick={() => go("/workflows/" + row.id)}
        >
          {t("Open workflow and runs")}
        </Button>
      </div>
    </Dialog>
  );
}

export function WebRoutines() {
  const owner = useOwner();
  const list = useOp("routines.webhooks", {}, { topics: ["workflows", "workflow_runs"] });
  const names = useNames();
  const [selected, setSelected] = useQueryValue("event");
  const [, setProposal] = useQueryValue("proposal");
  const select = (id: string | null) => {
    setProposal(null);
    setSelected(id);
  };
  const [editing, setEditing] = useState<WebRoutine | null>();
  const item = list.data?.find((w) => w.id === selected);
  const add = owner ? (
    <Button kind="primary" icon={Webhook} onClick={() => setEditing(null)}>
      {t("Start from another app")}
    </Button>
  ) : undefined;
  return (
    <>
      <div className="mb-5 flex flex-wrap items-center justify-between gap-2">
        <p className="max-w-md text-sm text-mute">
          {t("Let an app notify your agent when something happens, such as a new enquiry or a paid order.")}
        </p>
        {list.data?.length ? add : null}
      </div>
      <Load
        query={list}
        isEmpty={(l) => l.length === 0}
        empty={<Empty icon={Webhook} title={t("No apps are starting routines yet")} action={add} />}
      >
        {(rows) => (
          <List aria-label={t("From apps")}>
            {rows.map((w) => (
              <Row
                key={w.id}
                title={w.draft.title}
                sub={[
                  w.draft.only?.find((r) => r.path === "type" || r.path === "/type")?.equals ??
                    t("Matching event"),
                  names.agent(w.draft.agent_id),
                ].join(" · ")}
                onOpen={() => select(w.id)}
                meta={
                  <Status tone={w.enabled ? "done" : "quiet"}>
                    {w.enabled ? (w.unpublished ? t("Earlier version is live") : listening()) : t("Off")}
                  </Status>
                }
              />
            ))}
          </List>
        )}
      </Load>
      {selected && !item && list.isSuccess && (
        <p role="status">{t("This routine is no longer here. Check Workflows for a changed version.")}</p>
      )}
      {owner && editing !== undefined ? (
        <Edit
          row={editing ?? undefined}
          onClose={() => setEditing(undefined)}
          onSaved={(r) => {
            setEditing(undefined);
            void list.refetch();
            select(r.id);
          }}
        />
      ) : (
        item && (
          <Setup
            key={item.id + ":" + item.hash}
            row={item}
            onClose={() => select(null)}
            edit={() => setEditing(item)}
            refresh={() => void list.refetch()}
          />
        )
      )}
    </>
  );
}
