import { ArrowUpRight, CalendarClock, ListChecks, ScanSearch } from "lucide-react";
import { type Agent, useOp } from "@/engine";
import { t } from "@/i18n";
import { Button } from "@/kit";
import { Link } from "@/shell/router";
import { agentName, cleanText } from "./names";
import { Face } from "./use-agents";

export function FirstTaskLink({ agent }: { agent: Agent }) {
  const chats = useOp(
    "conversations.list",
    { agent_id: agent.id, history: { order: "created" } },
    { enabled: agent.origin === "first-task:en" || agent.origin === "first-task:hi" },
  );
  const chat = chats.data?.find(
    (c) => !c.parent_id && c.about?.type === "first_task" && c.about.id === agent.id,
  );
  return (
    chat && (
      <Button asChild>
        <Link to={`/chat/${chat.id}`}>{t("First task")}</Link>
      </Button>
    )
  );
}

/** Suggested assignments only. The user may edit or ignore them. A profile is never copied into a prompt. */
export function FirstTask({ agent, write }: { agent: Agent; write: (text: string) => void }) {
  const choices = [
    {
      icon: ListChecks,
      label: t("Plan a first assignment"),
      detail: t("Agree on an outcome and what to deliver."),
      text: t(
        "Ask me one question about the result I want from your role. Then propose a small first assignment with steps, a deliverable and a way to check it. Wait for my answer before acting.",
      ),
    },
    {
      icon: ScanSearch,
      label: t("Review open work"),
      detail: t("Find the most useful next step."),
      text: t(
        "Review open work relevant to your role. Pick the most important unfinished item and link to the evidence. If there is no work yet, ask what I can share. Don’t change anything.",
      ),
    },
    {
      icon: CalendarClock,
      label: t("Design a regular check"),
      detail: t("Decide what deserves a heads-up."),
      text: t(
        "Suggest one regular check that would help in your role. Describe the inputs, schedule, cost and when you would alert me. Ask about any missing details. Don’t schedule it yet.",
      ),
    },
  ];
  const role = cleanText(agent.role || agent.description);
  return (
    <div
      className="mt-5"
      role="group"
      aria-label={t("First assignments for {name}", { name: agentName(agent) })}
    >
      <div className="mb-2 flex min-w-0 items-center gap-2 text-sm">
        <Face agent={agent} size={22} />
        <span className="max-w-[65%] truncate font-medium">{agentName(agent)}</span>
        {role && (
          <span className="truncate text-mute" title={role}>
            · {role}
          </span>
        )}
      </div>
      <div className="grid grid-cols-3 gap-2 narrow:grid-cols-1">
        {choices.map(({ icon: Icon, label, detail, text }) => (
          <button
            type="button"
            className="group relative flex min-w-0 flex-col items-start rounded-xl border bg-surface p-3 text-left text-sm transition-colors hover:border-accent-line hover:bg-accent-soft narrow:flex-row narrow:items-center narrow:gap-2"
            key={label}
            onClick={() => write(text)}
          >
            <Icon className="mb-2 shrink-0 text-accent-text narrow:mb-0" size={17} aria-hidden />
            <span className="font-medium">{label}</span>
            <span className="mt-1 text-mute narrow:hidden">{detail}</span>
            <ArrowUpRight
              className="absolute top-3 right-3 text-mute group-hover:text-accent-text narrow:static narrow:ml-auto"
              size={15}
              aria-hidden
            />
          </button>
        ))}
      </div>
    </div>
  );
}
