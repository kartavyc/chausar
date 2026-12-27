import { InterviewCalendarSetup } from "./calendar";
import { ChevronRight } from "lucide-react";
import type { Connection } from "@/contracts";
import { useOp } from "@/engine";
import { t } from "@/i18n";
import { Button } from "@/kit";
import { canOpen, openPanel } from "@/shell/panel";
import { useCan, useOwner } from "@/shell/role";

// The same direct services as careers::messages::connector. A browser sign-in to a
// chat tool is not authority for inbox.send. Never ask a provider to check on page load.
const mail = ["gmail", "outlook", "mail"];
const whatsapp = ["whatsapp"];
const calendar = ["gcal", "outlook_calendar"];
const names: Record<string, string> = {
  gmail: "Gmail",
  outlook: "Outlook",
  mail: "Other email",
  whatsapp: "WhatsApp Business",
  gcal: "Google Calendar",
  outlook_calendar: "Outlook Calendar",
};

function state(accounts: Connection[], ids: string[]) {
  const all = accounts.filter(
    (c) => ids.includes(c.connector) && !c.orphaned && !c.belongs_to && c.state !== "removed",
  );
  const service = ids.find((id) => all.some((c) => c.connector === id && c.state === "ready"));
  if (!service) return all.length ? t("Check setup") : t("Not connected");
  const usable = all.filter(
    (c) => c.connector === service && c.account && (c.state === "ready" || c.state === "needs_attention"),
  );
  if (usable.length > 1) return t("Multiple accounts");
  return usable[0]?.state === "ready" ? t("Connected") : t("Check setup");
}

export function ServiceConnections() {
  const owner = useOwner();
  const can = useCan();
  const show = owner === true && can("connections.list") && can("connections.start") && canOpen("connector");
  const q = useOp("connections.list", {}, { enabled: show, topics: ["connections"] });
  if (!show) return null;
  if (q.error)
    return (
      <Button size="sm" kind="ghost" onClick={() => void q.refetch()}>
        {t("Check message accounts again")}
      </Button>
    );
  if (!q.data) return null;
  const email = state(q.data, mail);
  const phone = state(q.data, whatsapp);
  const setup = (ids: string[]) =>
    ids.map((id) => (
      <Button key={id} size="sm" onClick={() => openPanel("connector", id)}>
        {t(names[id]!)}
      </Button>
    ));
  return (
    <details className="group mb-4 border-b border-line pb-3">
      <summary className="flex cursor-pointer list-none flex-wrap items-center gap-x-4 gap-y-1 text-sm text-fg2">
        <span className="flex items-center gap-1 font-medium text-fg">
          <ChevronRight size={14} aria-hidden className="group-open:rotate-90" />
          {t("Messages and calendar")}
        </span>
        <span>{t("Email · {state}", { state: email })}</span>
        <span>{t("WhatsApp · {state}", { state: phone })}</span>
      </summary>
      <div className="mt-3 space-y-3 text-sm">
        <p>
          {t(
            "Composio connects apps for chat. Candidate messages need a direct account. For a new Gmail or WhatsApp connection, choose Advanced setup for direct workflows.",
          )}
        </p>
        <p className="text-fg2">
          {t(
            "Candidates with a phone number get WhatsApp messages. Others get email. Connection status does not confirm delivery.",
          )}
        </p>
        <div className="flex flex-wrap gap-2">{setup([...mail, ...whatsapp])}</div>
        <InterviewCalendarSetup accounts={q.data.filter((a) => calendar.includes(a.connector))} />
        <div className="flex flex-wrap items-center gap-2">
          <span className="text-fg2">
            {t("Optional calendar · {state}", { state: state(q.data, calendar) })}
          </span>
          {setup(calendar)}
        </div>
      </div>
    </details>
  );
}
