import { desktopChat } from "./history-layout";
import { openPanel } from "@/shell/panel";
import { FirstChoices, type FirstChoice } from "./first-choice";
import { useState, type RefObject } from "react";
import {
  ArrowUpRight,
  BookOpen,
  FileText,
  FolderOpen,
  ListChecks,
  Route,
  Users,
  type LucideIcon,
} from "lucide-react";
import { type Agent, type Conversation, useHasAll, useOp, useWorkspace } from "@/engine";
import { agentName, cleanText } from "@/features/agents/names";
import { hasSkill } from "@/features/agents/skill-access";
import { Face, useAgents } from "@/features/agents/use-agents";
import { t } from "@/i18n";
import { Button, cx, useStore } from "@/kit";
import { useCan } from "@/shell/role";
import { Link, go } from "@/shell/router";
import type { ComposerHandle } from "./composer";
import { draftStore, useDraftKey, type DraftStore } from "./drafts";
import { selectedSkill } from "./use-here";
import { WorkspacePicker, useWorkspaceFiles } from "./workspace-context";

type Editor = RefObject<ComposerHandle | null>;
type Props = {
  conversation: Conversation;
  area: string;
  docked?: boolean;
  composer: Editor;
  writable: boolean;
  beside?: boolean;
};

/** This is a local invitation, never an agent turn. No file names are requested until the picker opens. */
export function InitialChat({ conversation: c, area, composer, writable, beside, docked }: Props) {
  const ws = useWorkspace();
  const { byId, query } = useAgents();
  const me = useOp("people.me", {});
  const can = useCan();
  const key = useDraftKey(area);
  const source = draftStore(key);
  const writing = useStore(source, busy);
  const team = c.kind === "group" || c.agent_ids.length > 1;
  const list = c.agent_ids.flatMap((id) => {
    const a = byId.get(id);
    return a && a.workspace_id === ws.id && !a.hidden ? [a] : [];
  });
  const agent = list.find((a) => a.id === c.agent_ids[0]);
  const current =
    c.workspace_id === ws.id &&
    ws.state === "active" &&
    me.isSuccess &&
    (!me.data.workspaces || me.data.workspaces.includes(ws.id)) &&
    query.isSuccess;
  const available = agent?.state === "active";
  const open = writable && c.state === "open" && !c.active.length && !beside;
  const compact = !open || writing;
  if (!current || c.queued || c.active.length)
    return (
      <div className="grid min-h-0 flex-1 place-items-center text-sm text-fg2">
        {c.queued > 0 && t("Your messages are waiting below")}
      </div>
    );
  const missing = !available && open;
  const title = team ? t("Your team") : agent && agentName(agent);
  const detail =
    team && agent && available && list.some((other) => other.id !== agent.id && other.state === "active")
      ? t("{name} answers first. Use @ to ask another agent.", { name: agentName(agent) })
      : !team && agent && !agent.lead
        ? cleanText(agent.description || agent.role)
        : "";
  return (
    <section
      aria-label={t("Start this conversation")}
      className="@container min-h-0 flex-1 overflow-y-auto px-5 py-4"
    >
      <div className="mx-auto flex min-h-full w-full max-w-[40rem] flex-col justify-center gap-4">
        <div className="flex flex-col items-center gap-2 text-center">
          {!docked && (
            <div className="flex -space-x-1.5" aria-hidden>
              {list.slice(0, 4).map((a) => (
                <span key={a.id} className="rounded-xl ring-2 ring-bg">
                  <Face agent={a} size={compact ? 30 : team ? 36 : 44} />
                </span>
              ))}
              {!list.length && <Users className="text-fg2" size={26} />}
            </div>
          )}
          {!docked && title && (
            <h2 className={cx("max-w-full truncate font-semibold", compact ? "text-base" : "text-xl")}>
              {title}
            </h2>
          )}
          {missing ? (
            <>
              <p className="text-sm text-fg2">
                {agent?.state === "paused" ? t("This agent is paused.") : t("This agent is unavailable.")}{" "}
                {can("conversations.update") &&
                  (c.kind === "direct" || c.kind === "group") &&
                  t("Choose another agent in Team and tasks.")}
              </p>
              {agent && can("agents.create") && can("agents.get") && (
                <Link
                  className="text-sm font-medium text-accent-text hover:underline"
                  to={"/agents/" + encodeURIComponent(agent.id)}
                >
                  {t("Check the agent")}
                </Link>
              )}
            </>
          ) : (
            !compact && (
              <p className="line-clamp-2 max-w-sm text-sm text-fg2 wrap-anywhere" dir="auto">
                {detail || t("What would you like to get done?")}
              </p>
            )
          )}
        </div>
        {!compact && available && agent && (c.kind === "direct" || c.kind === "group") && (
          <Starts
            key={JSON.stringify([key, c.agent_ids])}
            chat={c.id}
            composer={composer}
            source={source}
            agent={agent}
            personal={!team && me.data.role === "owner"}
            team={team}
          />
        )}
      </div>
    </section>
  );
}

function busy(d: ReturnType<DraftStore["get"]>) {
  return !!(
    d.text ||
    d.files.length ||
    d.tool ||
    d.tab ||
    d.skill ||
    d.unsaved ||
    d.saved.some((item) => item.uncertain)
  );
}

function Starts({
  chat,
  source,
  agent,
  composer,
  personal,
  team,
}: {
  chat: string;
  source: DraftStore;
  agent: Agent;
  composer: Editor;
  personal: boolean;
  team: boolean;
}) {
  const can = useCan();
  const browse = useWorkspaceFiles();
  const [picking, pick] = useState(false);
  const planAccess =
    useHasAll(["plans.list", "plans.get"]) && personal && can("plans.list") && can("plans.get");
  const plans = useOp("plans.list", {}, { enabled: planAccess, topics: ["plans"] });
  const plan = planAccess && plans.isSuccess && plans.data.find((p) => p.state !== "ended");
  const skillAccess = useHasAll(["skills.list", "skills.read"]) && !team && can("skills.list");
  const skills = useOp("skills.list", {}, { enabled: skillAccess, topics: ["skills", "skill_versions"] });
  const skill =
    skillAccess &&
    skills.isSuccess &&
    skills.data.find(
      (s) =>
        s.workspace_id === agent.workspace_id &&
        hasSkill(agent, s) &&
        !s.flag &&
        !s.proposed &&
        // Every new workspace already has a general offer to explore paid work.
        !(s.name === "finding-your-work" && s.origin === "chausar"),
    );
  const explore = personal && agent.lead && !plan;
  // The agent's profile, plan title and skill text never become draft instructions.
  function write(text: string) {
    if (!composer.current) return;
    source.set((d) => (busy(d) ? d : { ...d, text }));
    composer.current.focus();
  }
  const earn = t(
    "Ask me one question at a time about my skills and available hours. Then suggest one service I could offer and how to find the first customer.",
  );
  const brief = t(
    "Help me write a brief. Ask about the audience, deliverable and deadline, then draft a checklist for review.",
  );
  const starters: FirstChoice[] = [];
  if (explore && !skill) {
    starters.push({
      direction: "income",
      label: t("Explore paid work"),
      detail: t("Draft a question about my skills"),
      icon: Route,
      preview: earn,
      pick: () => write(earn),
    });
    if (browse)
      starters.push({
        direction: "file",
        label: t("Work from a file"),
        detail: t("Preview, attach or quote"),
        icon: FolderOpen,
        preview: t(
          "Choose a workspace file to preview. Attach that version or add an excerpt to your draft.",
        ),
        pick: () => pick(true),
      });
    starters.push({
      direction: "brief",
      label: t("Draft a brief"),
      detail: t("Decide what success looks like"),
      icon: FileText,
      preview: brief,
      pick: () => write(brief),
    });
  }
  return (
    <>
      {starters.length ? (
        desktopChat() ? (
          <div className="flex flex-wrap justify-center gap-1">
            {starters.map(({ label, icon, preview, pick }) => (
              <Button key={label} size="sm" kind="ghost" icon={icon} title={preview} onClick={pick}>
                {label}
              </Button>
            ))}
          </div>
        ) : (
          <FirstChoices items={starters} />
        )
      ) : (
        <div className="flex flex-col gap-2 @min-[31rem]:flex-row">
          {plan ? (
            <Start
              icon={Route}
              label={t("Review your plan")}
              detail={cleanText(plan.title)}
              tone="text-accent-text"
              open={() =>
                desktopChat() && plan.conversation_id === chat
                  ? openPanel("plan", plan.id)
                  : go("/plans/" + encodeURIComponent(plan.id))
              }
              link
            />
          ) : explore ? (
            <Start
              icon={Route}
              label={t("Explore paid work")}
              detail={t("Draft a question about my skills")}
              tone="text-accent-text"
              open={() => write(earn)}
            />
          ) : (
            <Start
              icon={ListChecks}
              label={t("Break down a task")}
              detail={t("Draft a request for next steps")}
              tone="text-accent-text"
              open={() =>
                write(
                  t(
                    "Ask me what I need to finish and by when. Then suggest the first three steps and what I should check at each step.",
                  ),
                )
              }
            />
          )}
          {browse && (
            <Start
              icon={FolderOpen}
              label={t("Work from a file")}
              detail={t("Preview, attach or quote")}
              tone="text-prod"
              open={() => pick(true)}
            />
          )}
          {skill && skill.current ? (
            <Start
              key={skill.current.id}
              icon={BookOpen}
              label={t("Add a skill to your draft")}
              detail={cleanText(skill.name) + " · " + t("Version {n}", { n: skill.current.version })}
              tone="text-mkt"
              open={() => {
                if (!composer.current) return;
                source.set((d) => (busy(d) ? d : { ...d, skill: selectedSkill(skill, agent) }));
                composer.current.focus();
              }}
            />
          ) : (
            <Start
              icon={FileText}
              label={t("Draft a brief")}
              detail={t("Decide what success looks like")}
              tone="text-mkt"
              open={() => write(brief)}
            />
          )}
        </div>
      )}
      {!desktopChat() && (
        <p className="text-center text-xs text-mute">
          {t("Pick a starting point or write your own request. You decide when to send.")}
        </p>
      )}
      {browse && picking && (
        <WorkspacePicker
          close={() => {
            pick(false);
            composer.current?.focus();
          }}
          attach={(file) => composer.current?.attach(file)}
          quote={(words) => composer.current?.quote(words)}
        />
      )}
    </>
  );
}

function Start({
  icon: Icon,
  label,
  detail,
  open,
  tone,
  link,
}: {
  icon: LucideIcon;
  label: string;
  detail: string;
  open: () => void;
  tone: string;
  link?: boolean;
}) {
  return (
    <button
      type="button"
      onClick={open}
      className="flex min-w-0 items-center gap-3 rounded-xl border border-line bg-surface p-3 text-left hover:border-accent hover:bg-hover @min-[31rem]:flex-1 @min-[31rem]:flex-col @min-[31rem]:items-start @min-[31rem]:p-4"
    >
      <span className={cx("grid size-8 shrink-0 place-items-center rounded-lg bg-current/8", tone)}>
        <Icon size={18} aria-hidden />
      </span>
      <span className="flex min-w-0 flex-col gap-1">
        <span className="text-sm font-semibold wrap-anywhere">
          {label}
          {link && <ArrowUpRight size={14} className="ml-1 inline" aria-hidden />}
        </span>
        <span className="line-clamp-2 text-xs text-fg2 wrap-anywhere" dir="auto">
          {detail}
        </span>
      </span>
    </button>
  );
}
