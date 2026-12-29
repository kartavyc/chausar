import { SpecialistPicker } from "@/features/specialists/picker";
import {
  Brain,
  CirclePause,
  CirclePlay,
  MessageSquare,
  MoreHorizontal,
  PanelsTopLeft,
  Plus,
} from "lucide-react";
import { useAgentActions } from "./actions";
import { useState, useRef } from "react";
import { type Agent, type Run, useAction, useOp } from "@/engine";
import { t, tn } from "@/i18n";
import { said } from "@/i18n/said";
import {
  Button,
  ContextMenu,
  IconButton,
  List,
  Load,
  Menu,
  Page,
  Row,
  Section,
  StateLabel,
  full,
} from "@/kit";
import { useAgentAccess, useCan, useOwner } from "@/shell/role";
import { go, useQueryValue } from "@/shell/router";
import { RemovalHistory } from "./removal-status";
import { AgentDefaults } from "./defaults";
import { SharedGuidance } from "./guidance";
import { useCorrectComputer } from "./open-computer";
import { useComputers } from "./computers";
import { RequiredAi } from "./required-ai";
import { Transfer } from "./transfer";
import { NewAgent } from "./new-agent";
import { StopAllButton } from "./stop-all";
import { Face, useAgents } from "./use-agents";
import { about } from "./words";
import { agentName } from "./names";

/** The team: who there is, what each is for, and what each is doing now. */
export default function Team() {
  const computers = useComputers();
  if (!useCorrectComputer())
    return (
      <Page title={t("Agents")} tools={computers}>
        <p role="alert">
          {t("This computer link expired. Choose a computer again or open the current team.")}
        </p>
        <Button className="mt-3" onClick={() => go("/agents", { replace: true })}>
          {t("Open current team")}
        </Button>
      </Page>
    );
  return <CurrentTeam />;
}

function CurrentTeam() {
  const computers = useComputers();
  const { query, team } = useAgents();
  const controls = useAgentActions();
  const runs = useOp("runs.list", { open: true, limit: 100 }, { topics: ["messages", "tasks", "runs"] });
  const [isNew, setNew] = useQueryValue("new");
  // A new agent is the owner's decision (`agents.create` is Admin).
  const owner = useOwner() === true;
  const [showAway, setShowAway] = useState(false);
  const away = (query.data ?? []).filter((a) => a.state === "archived");
  const [showHidden, setShowHidden] = useState(false);
  const hidden = (query.data ?? []).filter((a) => a.hidden && a.state !== "archived");
  const arrange = useAction("agents.arrange");
  const canArrange = useCan()("agents.arrange");
  const access = useAgentAccess();
  // The list as the engine orders it, apart from groups: moving swaps two neighbours of one group.
  const order = team.map((a) => a.id);
  const move = (a: Agent, by: -1 | 1) => {
    if (!canArrange || !access(order, "manage") || a.lead) return;
    const mates = team.filter(
      (x) => (x.folder ?? "") === (a.folder ?? "") && x.pinned === a.pinned && !x.lead,
    );
    const to = mates[mates.findIndex((x) => x.id === a.id) + by];
    if (!to) return;
    const next = [...order];
    const [i, j] = [next.indexOf(a.id), next.indexOf(to.id)];
    [next[i], next[j]] = [next[j] as string, next[i] as string];
    return () => arrange.mutate({ ids: next });
  };
  const groups = [...new Set(team.map((a) => a.folder ?? ""))].toSorted((x, y) =>
    x === "" ? -1 : y === "" ? 1 : x.localeCompare(y),
  );
  const nowOf = (a: Agent) => (runs.data ?? []).filter((r) => r.agent_id === a.id);
  return (
    <Page
      title={t("Agents")}
      tools={computers}
      actions={
        <>
          <Button icon={Brain} onClick={() => go("/agents/known")}>
            <span className="narrow:sr-only">{t("What they know")}</span>
          </Button>
          {owner && <Transfer team={team} existing={query.data ?? []} />}
          <StopAllButton />
          {owner && (
            <Button kind="primary" icon={Plus} onClick={() => setNew("1")}>
              {t("New agent")}
            </Button>
          )}
        </>
      }
    >
      <Load query={query}>
        {() => (
          <>
            {owner && <SpecialistPicker />}
            {owner && <SharedGuidance />}
            {owner && <RequiredAi />}
            {owner && <AgentDefaults agents={(query.data ?? []).filter((a) => a.state !== "archived")} />}
            {groups.map((g) => (
              <Section key={g} title={g || undefined} className={g ? "mt-8" : undefined}>
                <List>
                  {team
                    .filter((a) => (a.folder ?? "") === g)
                    .map((a) => (
                      <Member
                        key={a.id}
                        a={a}
                        controls={controls}
                        runs={nowOf(a)}
                        move={{ up: move(a, -1), down: move(a, 1) }}
                      />
                    ))}
                </List>
              </Section>
            ))}
          </>
        )}
      </Load>
      {hidden.length > 0 && (
        <Section className="mt-8">
          <Button
            kind="ghost"
            size="sm"
            aria-expanded={showHidden}
            onClick={() => setShowHidden(!showHidden)}
          >
            {tn(hidden.length, "1 hidden agent", "{n} hidden agents")}
          </Button>
          {showHidden && (
            <List className="mt-1">
              {hidden.map((a) => (
                <Member key={a.id} a={a} runs={[]} controls={controls} />
              ))}
            </List>
          )}
        </Section>
      )}
      {away.length > 0 && (
        <Section className="mt-8">
          <Button kind="ghost" size="sm" aria-expanded={showAway} onClick={() => setShowAway(!showAway)}>
            {tn(away.length, "1 archived agent", "{n} archived agents")}
          </Button>
          {showAway && (
            <List className="mt-1">
              {away.map((a) => (
                <Member key={a.id} a={a} runs={[]} controls={controls} />
              ))}
            </List>
          )}
        </Section>
      )}
      {owner && <RemovalHistory />}
      {controls.panels}
      {isNew && owner && <NewAgent onClose={() => setNew(null)} />}
    </Page>
  );
}

function Member({
  a,
  runs,
  move,
  controls,
}: {
  a: Agent;
  runs: Run[];
  move?: { up?: () => void; down?: () => void };
  controls: ReturnType<typeof useAgentActions>;
}) {
  const pause = useAction("agents.pause");
  const resume = useAction("agents.resume");
  const attention = runs.find(
    (r) =>
      r.state === "waiting" &&
      r.waiting.some(
        (w) => ["owner", "approval", "connection"].includes(w.kind) || (w.kind === "provider" && !w.until),
      ),
  );
  const waiting = attention ?? runs.find((r) => r.state === "waiting");
  const delay = waiting ? a.waiting?.find((w) => w.run_id === waiting.id) : a.waiting?.[0];
  const busy = runs.find((r) => r.state !== "waiting");
  const paused = a.state === "paused";
  // Anyone working here may pause one; setting it going again is the owner's, and a viewer looks.
  const can = useCan();
  const access = useAgentAccess();
  const channelWork = can("messages.send") && access([a.id], "chat") ? (a.queued_channel_work ?? 0) : 0;
  const { openAgent } = controls;
  const [show, setShow] = useState(false);
  const ref = useRef<HTMLButtonElement>(null);
  const items = controls.actions(a, () => ref, move);
  const visible = a.state !== "archived" && !a.hidden;
  return (
    <ContextMenu items={items}>
      <Row
        onKeyDown={(e) => {
          if ((e.key === "F10" && e.shiftKey) || e.key === "ContextMenu") {
            if (!items.some((item) => item && item !== "separator")) return;
            e.preventDefault();
            e.stopPropagation();
            ref.current?.focus();
            setShow(true);
          }
        }}
        lead={<Face agent={a} size={36} />}
        stack
        showActions
        className="[&>div]:min-h-16 [&_a]:wrap-anywhere"
        title={
          <>
            {agentName(a)}
            {a.role && !a.lead && <span className="ml-2 font-normal text-mute narrow:hidden">{a.role}</span>}
          </>
        }
        sub={
          <>
            {a.unread > 0 && (
              <span className="mr-2 text-accent-text">{t("{n} unread", { n: a.unread })}</span>
            )}
            {channelWork > 0 && (
              <span className="mr-2 text-mute">
                {tn(channelWork, "1 team request queued", "{n} team requests queued")}
              </span>
            )}
            {delay ? (
              <>
                {waiting && <>{waiting.title} · </>}
                {said(delay.because)}
                {delay.until && <> · {t("Until {time}", { time: full(delay.until) })}</>}
              </>
            ) : (
              ((waiting ?? busy)?.title ?? about(a))
            )}
          </>
        }
        meta={
          paused ? (
            <StateLabel state="paused" />
          ) : attention ? (
            <StateLabel state="needs_you" />
          ) : waiting || delay ? (
            <StateLabel state="waiting" />
          ) : busy ? (
            <StateLabel state="working" />
          ) : null
        }
        actions={
          <>
            {/* Keep the menu trigger visible so dialogs can always return focus to it. */}
            <div className="hidden items-center gap-1.5 group-focus-within/row:flex group-hover/row:flex touch:flex">
              {visible && controls.allowChat(a.id) && (
                <Button size="sm" icon={MessageSquare} onClick={() => go(`/chat/new?with=${a.id}`)}>
                  {t("Message")}
                </Button>
              )}
              {openAgent && !paused && visible && (
                <IconButton
                  size="sm"
                  icon={PanelsTopLeft}
                  label={t("Open {name} in the agent window", { name: agentName(a) })}
                  onClick={() => openAgent(a.id)}
                />
              )}
              {visible && access([a.id], "manage") && can(paused ? "agents.resume" : "agents.pause") && (
                <IconButton
                  size="sm"
                  className="narrow:hidden"
                  icon={paused ? CirclePlay : CirclePause}
                  label={paused ? t("Resume") : t("Pause")}
                  onClick={() => (paused ? resume : pause).mutate({ id: a.id })}
                />
              )}
            </div>
            {items.some((item) => item && item !== "separator") && (
              <Menu
                open={show}
                onOpenChange={setShow}
                trigger={
                  <IconButton
                    ref={ref}
                    size="sm"
                    icon={MoreHorizontal}
                    label={t("Arrange {name}", { name: agentName(a) })}
                  />
                }
                items={items}
              />
            )}
          </>
        }
        to={`/agents/${a.id}`}
      />
    </ContextMenu>
  );
}
