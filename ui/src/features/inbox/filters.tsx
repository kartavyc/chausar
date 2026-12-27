import { SlidersHorizontal } from "lucide-react";
import { useState } from "react";
import type { Connection, ThreadsQuery } from "@/contracts";
import { useOp } from "@/engine";
import { useAgents } from "@/features/agents/use-agents";
import { agentName } from "@/features/agents/names";
import { t } from "@/i18n";
import { Button, Checkbox, Dialog, Field, Input, Select } from "@/kit";

export type Filters = Pick<
  ThreadsQuery,
  | "channel"
  | "connection_id"
  | "assigned"
  | "unassigned"
  | "sender"
  | "subject"
  | "unread_only"
  | "has_files"
  | "delivery_issue"
>;
export function accountName(c: Connection | undefined) {
  return c?.account?.email || c?.account?.handle || c?.label || c?.account?.name;
}

const ALL = "all";
const UNASSIGNED = "nobody";

function Form({
  value,
  accounts,
  apply,
}: {
  value: Filters;
  accounts: Connection[];
  apply: (v: Filters) => void;
}) {
  const { team } = useAgents();
  const { data } = useOp("connectors.list", {}, { topics: ["connections"] });
  const [q, set] = useState(value);
  const channels = (data?.connectors ?? []).filter((c) =>
    c.triggers.some((e) => e === "message received" || e === "email received"),
  );
  const matching = accounts.filter(
    (c) => channels.some((ch) => ch.id === c.connector) && (!q.channel || c.connector === q.channel),
  );
  return (
    <form
      className="grid gap-4"
      onSubmit={(e) => {
        e.preventDefault();
        apply({ ...q, sender: q.sender?.trim() || undefined, subject: q.subject?.trim() || undefined });
      }}
    >
      <div className="grid gap-3 sm:grid-cols-2">
        <Field label={t("Channel")}>
          <Select
            label={t("Channel")}
            value={q.channel ?? ALL}
            options={[
              { value: ALL, label: t("All channels") },
              ...channels.map((c) => ({ value: c.id, label: c.name })),
            ]}
            onChange={(channel) =>
              set({ ...q, channel: channel === ALL ? undefined : channel, connection_id: undefined })
            }
          />
        </Field>
        <Field label={t("Account")}>
          <Select
            label={t("Account")}
            value={q.connection_id ?? ALL}
            options={[
              { value: ALL, label: t("All accounts") },
              ...matching.map((c) => ({ value: c.id, label: accountName(c) ?? c.connector })),
            ]}
            onChange={(id) => set({ ...q, connection_id: id === ALL ? undefined : id })}
          />
        </Field>
      </div>
      <Field label={t("Responsible agent")}>
        <Select
          label={t("Responsible agent")}
          value={q.unassigned ? UNASSIGNED : (q.assigned ?? ALL)}
          options={[
            { value: ALL, label: t("Everyone") },
            { value: UNASSIGNED, label: t("Unassigned") },
            ...team.map((a) => ({ value: a.id, label: agentName(a) })),
          ]}
          onChange={(id) =>
            set({
              ...q,
              assigned: id === ALL || id === UNASSIGNED ? undefined : id,
              unassigned: id === UNASSIGNED,
            })
          }
        />
      </Field>
      <Field label={t("Sender or domain")}>
        <Input
          placeholder={t("Email, phone or @example.com")}
          value={q.sender ?? ""}
          onChange={(e) => set({ ...q, sender: e.target.value })}
        />
      </Field>
      <Field label={t("Subject contains")}>
        <Input value={q.subject ?? ""} onChange={(e) => set({ ...q, subject: e.target.value })} />
      </Field>
      <Checkbox
        label={t("Unread only")}
        checked={!!q.unread_only}
        onChange={(v) => set({ ...q, unread_only: v })}
      />
      <Checkbox
        label={t("Has incoming files")}
        checked={!!q.has_files}
        onChange={(v) => set({ ...q, has_files: v })}
      />
      <Checkbox
        label={t("Failed or unconfirmed sends")}
        checked={!!q.delivery_issue}
        onChange={(v) => set({ ...q, delivery_issue: v })}
      />
      <div className="flex flex-wrap justify-end gap-2">
        <Button onClick={() => apply({})}>{t("Clear filters")}</Button>
        <Button kind="primary" type="submit">
          {t("Apply filters")}
        </Button>
      </div>
    </form>
  );
}

export function InboxFilters({
  value,
  accounts,
  onChange,
}: {
  value: Filters;
  accounts: Connection[];
  onChange: (v: Filters) => void;
}) {
  const [open, setOpen] = useState(false);
  const count = Object.values(value).filter(Boolean).length;
  return (
    <>
      <Button size="sm" onClick={() => setOpen(true)}>
        <SlidersHorizontal size={14} aria-hidden />
        {count ? t("Filters ({n})", { n: count }) : t("Filters")}
      </Button>
      {count > 0 && (
        <Button size="sm" onClick={() => onChange({})}>
          {t("Clear filters")}
        </Button>
      )}
      {open && (
        <Dialog title={t("Filter conversations")} open onOpenChange={setOpen}>
          <Form
            value={value}
            accounts={accounts}
            apply={(v) => {
              onChange(v);
              setOpen(false);
            }}
          />
        </Dialog>
      )}
    </>
  );
}
