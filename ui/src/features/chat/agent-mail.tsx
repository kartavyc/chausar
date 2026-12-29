import { type ComponentProps, createContext, use, useCallback, useState, useSyncExternalStore } from "react";
import type { AgentMailCard, Attachment } from "@/contracts";
import { useOp } from "@/engine";
import { t } from "@/i18n";
import { said } from "@/i18n/said";
import { Button, Facts, bytes } from "@/kit";
import { Link } from "@/shell/router";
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
  if (query.error)
    return (
      <div className="my-2 flex flex-wrap items-center gap-2 text-sm text-fg2">
        <span role="alert">{t("Email status is unavailable. Check Inbox before sending again.")}</span>
        <Button size="sm" busy={query.isFetching} onClick={() => void query.refetch()}>
          {t("Check again")}
        </Button>
      </div>
    );
  if (!query.data) return null;
  const refresh = () => query.refetch();
  return [...new Map(query.data.map((mail) => [mail.id, mail])).values()].map((mail) => (
    <Email key={mail.id} mail={mail} refresh={refresh} />
  ));
}

type ReviewedMail = AgentMailCard & { sender?: string | null; attachments?: Attachment[] | null };
function Email({ mail, refresh }: { mail: ReviewedMail; refresh: () => Promise<unknown> }) {
  return (
    <section className="my-2 max-w-lg space-y-2 rounded-lg border border-line bg-surface p-3 text-sm">
      <p className="font-medium">{t("Agent email")}</p>
      <Facts
        rows={[
          [t("From"), mail.sender && <bdi key="sender">{mail.sender}</bdi>],
          [t("Recipient"), <bdi key="recipient">{mail.recipient}</bdi>],
          [t("Subject"), mail.subject || t("No subject")],
          [
            t("Attachments"),
            !!mail.attachments?.length && (
              <ul key="attachments">
                {mail.attachments.map((file, index) => (
                  <li key={index} className="wrap-anywhere">
                    <bdi>{file.name}</bdi> · {bytes(file.size)}
                  </li>
                ))}
              </ul>
            ),
          ],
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
      {(mail.state === "uncertain" || mail.state === "failed") && (
        <Link
          to={"/inbox?t=" + encodeURIComponent(mail.thread_id)}
          className="inline-block text-link underline"
        >
          {mail.state === "uncertain"
            ? t("Review in Inbox before sending again")
            : t("Open the conversation")}
        </Link>
      )}
      {mail.state === "queued" && (
        <QueuedAgentMail id={mail.id} scheduledFor={mail.scheduled_for} refresh={refresh} />
      )}
    </section>
  );
}
