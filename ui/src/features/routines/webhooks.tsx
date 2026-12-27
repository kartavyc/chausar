import { ArrowRight, ChevronRight, Webhook } from "lucide-react";
import { useEffect, useState } from "react";
import type { HookFilter, HookCheck, WebRoutine, WebRoutineDraft } from "@/contracts";
import { asError, useCurrentServer, useOp, useAction, useCall } from "@/engine";
import { HookFilters } from "@/features/workflows/hook-filters";
import { useNames } from "@/features/workflows/names";
import { t } from "@/i18n";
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
  toastError,
} from "@/kit";
import { go, useQueryValue } from "@/shell/router";
import { useOwner } from "@/shell/role";

function sample(rules: HookFilter[]) {
  const root: Record<string, unknown> = Object.create(null);
  for (const rule of rules) {
    let obj = root;
    const parts = rule.path.split(".");
    const last = parts.pop()!;
    for (const part of parts) {
      const prev = obj[part];
      if (typeof prev === "string") return "";
      obj = (obj[part] ??= Object.create(null)) as Record<string, unknown>;
    }
    if (obj[last] !== undefined) return "";
    obj[last] = rule.equals;
  }
  if (!("type" in root)) root.type = "order.created";
  if (!("data" in root)) root.data = { id: "example-1" };
  return JSON.stringify(root, null, 2);
}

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
  const invalid =
    rules.some((r) => !/^[a-zA-Z0-9_-]+(\.[a-zA-Z0-9_-]+)*$/.test(r.path) || !r.equals.trim()) ||
    !sample(rules);
  const why =
    !d.title.trim() || !d.prompt.trim()
      ? t("Add a name and instructions.")
      : !names.team.some((a) => a.id === id)
        ? t("Choose an agent.")
        : invalid
          ? t("Use a different field path and a text value for each filter.")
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

function Copy({ label, value }: { label: string; value: string }) {
  return (
    <div className="flex items-center gap-2 rounded-lg border border-line bg-inner py-2 pl-3 pr-1">
      <span className="min-w-0 flex-1">
        <span className="block text-sm text-mute">{label}</span>
        <code className="block select-all break-all text-sm">{value}</code>
      </span>
      <CopyButton label={t("Copy {name}", { name: label.toLowerCase() })} text={value} />
    </div>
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
  const call = useCall();
  const publish = useAction("workflows.publish");
  const pause = useAction("workflows.pause");
  const [secret, setSecret] = useState("");
  const [busy, setBusy] = useState(false);
  const [rotate, setRotate] = useState(false);
  const url = new URL(row.path, server.url || window.location.origin);
  const local = ["localhost", "127.0.0.1", "[::1]"].includes(url.hostname);
  const changing = busy || publish.isPending || pause.isPending;
  useEffect(() => {
    if (!secret) return;
    const hide = () => setSecret("");
    const timer = window.setTimeout(hide, 60000);
    window.addEventListener("blur", hide);
    return () => {
      window.removeEventListener("blur", hide);
      window.clearTimeout(timer);
    };
  }, [secret]);
  const { draft: d } = row;
  const available = Boolean(names.team.some((a) => a.id === d.agent_id));
  const reveal = async (renew: boolean) => {
    if (changing) return;
    setBusy(true);
    try {
      const r = await call("workflows.hook_secret", {
        workflow_id: row.id,
        node_id: "incoming_event",
        renew,
      });
      if (document.visibilityState === "visible") setSecret(r.secret);
      setRotate(false);
      refresh();
    } catch (e) {
      toastError(asError(e));
    } finally {
      setBusy(false);
    }
  };
  const auth =
    d.check === "signature"
      ? "X-Chausar-Signature: t=…,v1=…"
      : d.check === "body_signature"
        ? "X-Hub-Signature-256: sha256=…"
        : "Authorization: Bearer …";
  const example = sample(d.only ?? []);
  const live = row.enabled && !row.unpublished;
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
              onClick={() => pause.mutate({ id: row.id }, { onSuccess: refresh })}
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
                  : !row.configured && !secret
                    ? t("Get the secret for the sending app first.")
                    : undefined
              }
              onClick={() =>
                publish.mutate({ id: row.id, hash: row.hash, version: row.version }, { onSuccess: refresh })
              }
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
            {live ? t("Listening") : row.enabled ? t("Earlier version is live") : t("Off")}
          </Status>
          {row.last_at && (
            <span className="text-sm text-mute">
              {t("Last event")} <Time at={row.last_at} />
            </span>
          )}
        </div>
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
        <div className="flex flex-col gap-2">
          <Copy label={t("Send events here")} value={url.href} />
          {local && (
            <p className="text-sm text-mute">
              {t("Only apps on this computer can reach this address. Keep Chausar running.")}
            </p>
          )}
          <code className="break-all text-sm">{auth}</code>
          {owner &&
            (rotate ? (
              <div className="flex flex-wrap items-center gap-2 rounded-lg border border-line p-3">
                <p className="text-sm">
                  {t("The existing secret will stop working immediately. Update the sending app too.")}
                </p>
                <Button size="sm" onClick={() => setRotate(false)}>
                  {t("Cancel")}
                </Button>
                <Button size="sm" busy={busy} onClick={() => void reveal(true)}>
                  {t("Replace secret")}
                </Button>
              </div>
            ) : secret ? (
              <>
                <Copy label={t("Secret")} value={secret} />
                <Button size="sm" className="self-start" onClick={() => setSecret("")}>
                  {t("Hide secret")}
                </Button>
              </>
            ) : (
              <div className="flex flex-wrap gap-2">
                <Button size="sm" busy={busy} onClick={() => void reveal(false)}>
                  {row.configured ? t("Show secret") : t("Get secret")}
                </Button>
                {row.configured && (
                  <Button size="sm" disabled={busy} onClick={() => setRotate(true)}>
                    {t("Replace secret")}
                  </Button>
                )}
              </div>
            ))}
        </div>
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
                  w.draft.only?.find((r) => r.path === "type")?.equals ?? t("Matching event"),
                  names.agent(w.draft.agent_id),
                ].join(" · ")}
                onOpen={() => setSelected(w.id)}
                meta={
                  <Status tone={w.enabled ? "done" : "quiet"}>
                    {w.enabled ? (w.unpublished ? t("Earlier version is live") : t("Listening")) : t("Off")}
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
            setSelected(r.id);
          }}
        />
      ) : (
        item && (
          <Setup
            key={item.id + ":" + item.draft.revision}
            row={item}
            onClose={() => setSelected(null)}
            edit={() => setEditing(item)}
            refresh={() => void list.refetch()}
          />
        )
      )}
    </>
  );
}
