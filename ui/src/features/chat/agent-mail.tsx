import { type ComponentProps, createContext, use, useCallback, useState, useSyncExternalStore } from "react";
import type { AgentMailCard } from "@/contracts";
import { useOp } from "@/engine";
import { t } from "@/i18n";
import { said } from "@/i18n/said";
import { Facts } from "@/kit";
import { useOwner } from "@/shell/role";
import { AgentMailState, QueuedAgentMail } from "../inbox/agent-mail";

function makePlacement() {
  const runs = new Map<string, Map<string, () => void>>();
  return {
    first: (run: string) => runs.get(run)?.keys().next().value,
    subscribe(run: string, message: string, update: () => void) {
      const rows = runs.get(run) ?? new Map<string, () => void>();
      runs.set(run, rows);
      rows.set(message, update);
      return () => {
        const first = rows.keys().next().value;
        rows.delete(message);
        if (!rows.size) runs.delete(run);
        else if (first === message) rows.values().next().value?.();
      };
    },
  };
}

const Placement = createContext<ReturnType<typeof makePlacement> | null>(null);

/** A run can span several chat rows. Its mail follows the first mounted row that used the tool. */
export function AgentMailPlacement(props: ComponentProps<"div">) {
  const [rows] = useState(makePlacement);
  return (
    <Placement value={rows}>
      <div {...props} />
    </Placement>
  );
}

export function AgentMail({ run, message }: { run: string; message: string }) {
  const owner = useOwner();
  return owner === true ? <PlacedMail run={run} message={message} /> : null;
}

function PlacedMail({ run, message }: { run: string; message: string }) {
  const rows = use(Placement);
  const subscribe = useCallback(
    (update: () => void) => rows?.subscribe(run, message, update) ?? (() => {}),
    [rows, run, message],
  );
  const first = () => !rows || rows.first(run) === message;
  const show = useSyncExternalStore(subscribe, first, first);
  return show ? <RunMail key={run} run={run} /> : null;
}

function RunMail({ run }: { run: string }) {
  const query = useOp("inbox.agent_mail", { id: run }, { topics: ["inbox_outbox"] });
  if (query.error || !query.data) return null;
  const refresh = () => query.refetch();
  return [...new Map(query.data.map((mail) => [mail.id, mail])).values()].map((mail) => (
    <Email key={mail.id} mail={mail} refresh={refresh} />
  ));
}

function Email({ mail, refresh }: { mail: AgentMailCard; refresh: () => Promise<unknown> }) {
  return (
    <section className="my-2 max-w-lg space-y-2 rounded-lg border border-line bg-surface p-3 text-sm">
      <p className="font-medium">{t("Agent email")}</p>
      <Facts
        rows={[
          [t("Recipient"), <bdi key="recipient">{mail.recipient}</bdi>],
          [t("Subject"), mail.subject],
        ]}
      />
      <p dir="auto" className="whitespace-pre-wrap wrap-anywhere">
        {mail.text}
      </p>
      <div
        role="status"
        className={mail.state === "queued" && mail.scheduled_for != null ? "sr-only" : undefined}
      >
        <AgentMailState state={mail.state} />
      </div>
      {mail.error && <p className="text-fail wrap-anywhere">{said(mail.error)}</p>}
      {mail.state === "queued" && (
        <QueuedAgentMail id={mail.id} scheduledFor={mail.scheduled_for} refresh={refresh} />
      )}
    </section>
  );
}
