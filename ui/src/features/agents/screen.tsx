import {
  ArrowDown,
  ArrowUp,
  Brain,
  CirclePause,
  CirclePlay,
  EyeOff,
  MessageSquare,
  MoreHorizontal,
  PanelsTopLeft,
  Pin,
  PinOff,
  Plus,
} from "lucide-react";
import { useAgentWindow } from "@/features/chat/dock-target";
import { useState } from "react";
import { type Agent, type Run, useAction, useOp } from "@/engine";
import { t, tn } from "@/i18n";
import { Button, IconButton, List, Load, Menu, Page, Row, Section, StateLabel } from "@/kit";
import { useOwner } from "@/shell/role";
import { go, useQueryValue } from "@/shell/router";
import { AgentDefaults } from "./defaults";
import { useCorrectComputer } from "./open-computer";
import { useComputers } from "./computers";
import { Transfer } from "./transfer";
import { NewAgent } from "./new-agent";
import { StopAllButton, StopFromAddress } from "./stop-all";
import { Face, useAgents } from "./use-agents";
import { about } from "./words";
import { agentName } from "./names";
import { useCan } from "@/shell/role";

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
  const openAgent = useAgentWindow();
  const runs = useOp("runs.list", { open: true, limit: 100 }, { topics: ["messages", "tasks"] });
  const [isNew, setNew] = useQueryValue("new");
  // A new agent is the owner's decision (`agents.create` is Admin).
  const owner = useOwner() === true;
  const [showAway, setShowAway] = useState(false);
  const away = (query.data ?? []).filter((a) => a.state === "archived");
  const [showHidden, setShowHidden] = useState(false);
  const hidden = (query.data ?? []).filter((a) => a.hidden && a.state !== "archived");
  const arrange = useAction("agents.arrange");
  const canArrange = useCan()("agents.arrange");
  // The list as the engine orders it, apart from groups: moving swaps two neighbours of one group.
  const order = team.map((a) => a.id);
  const move = (a: Agent, by: -1 | 1) => {
    const mates = team.filter(
      (x) => (x.folder ?? "") === (a.folder ?? "") && x.pinned === a.pinned && !x.lead,
    );
    const to = mates[mates.findIndex((x) => x.id === a.id) + by];
    if (!to) return;
    const next = [...order];
    const [i, j] = [next.indexOf(a.id), next.indexOf(to.id)];
    [next[i], next[j]] = [next[j] as string, next[i] as string];
    arrange.mutate({ ids: next });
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
          {owner && <Transfer team={team} />}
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
                        openAgent={openAgent}
                        runs={nowOf(a)}
                        move={canArrange && !a.lead ? (by) => move(a, by) : undefined}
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
                <Row
                  key={a.id}
                  lead={<Face agent={a} size={32} />}
                  title={agentName(a)}
                  sub={about(a)}
                  to={`/agents/${a.id}`}
                />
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
                <Row
                  key={a.id}
                  lead={<Face agent={a} size={32} />}
                  title={agentName(a)}
                  sub={about(a)}
                  to={`/agents/${a.id}`}
                />
              ))}
            </List>
          )}
        </Section>
      )}
      <StopFromAddress />
      {isNew && owner && <NewAgent onClose={() => setNew(null)} />}
    </Page>
  );
}

function Member({
  a,
  runs,
  move,
  openAgent,
}: {
  a: Agent;
  runs: Run[];
  move?: (by: -1 | 1) => void;
  openAgent: ReturnType<typeof useAgentWindow>;
}) {
  const pause = useAction("agents.pause");
  const resume = useAction("agents.resume");
  const waiting = runs.find((r) => r.state === "waiting");
  const busy = runs.find((r) => r.state !== "waiting");
  const paused = a.state === "paused";
  // Anyone working here may pause one; setting it going again is the owner's, and a viewer looks.
  const can = useCan();
  const update = useAction("agents.update");
  const owner = useOwner() === true;
  return (
    <Row
      lead={<Face agent={a} size={36} />}
      stack
      className="[&>div]:min-h-16"
      title={
        <>
          {agentName(a)}
          {a.role && !a.lead && <span className="ml-2 font-normal text-mute narrow:hidden">{a.role}</span>}
        </>
      }
      sub={(waiting ?? busy)?.title ?? about(a)}
      meta={
        paused ? (
          <StateLabel state="paused" />
        ) : waiting ? (
          <StateLabel state="needs_you" />
        ) : busy ? (
          <StateLabel state="working" />
        ) : null
      }
      actions={
        <>
          {can("conversations.create") && (
            <Button size="sm" icon={MessageSquare} onClick={() => go(`/chat/new?with=${a.id}`)}>
              {t("Message")}
            </Button>
          )}
          {openAgent && !paused && !a.hidden && (
            <IconButton
              size="sm"
              icon={PanelsTopLeft}
              label={t("Open {name} in the agent window", { name: agentName(a) })}
              onClick={() => openAgent(a.id)}
            />
          )}
          {can(paused ? "agents.resume" : "agents.pause") && (
            <IconButton
              size="sm"
              className="narrow:hidden"
              icon={paused ? CirclePlay : CirclePause}
              label={paused ? t("Resume") : t("Pause")}
              onClick={() => (paused ? resume : pause).mutate({ id: a.id })}
            />
          )}
          {can("agents.update") && (
            <Menu
              trigger={
                <IconButton
                  size="sm"
                  icon={MoreHorizontal}
                  label={t("Arrange {name}", { name: agentName(a) })}
                />
              }
              items={[
                !a.lead && {
                  label: a.pinned ? t("Unpin") : t("Keep at the top"),
                  icon: a.pinned ? PinOff : Pin,
                  onSelect: () => update.mutate({ id: a.id, pinned: !a.pinned }),
                },
                move && { label: t("Move up"), icon: ArrowUp, onSelect: () => move(-1) },
                move && { label: t("Move down"), icon: ArrowDown, onSelect: () => move(1) },
                !a.lead &&
                  owner && {
                    label: t("Keep out of the list"),
                    icon: EyeOff,
                    onSelect: () => update.mutate({ id: a.id, hidden: true }),
                  },
              ]}
            />
          )}
        </>
      }
      to={`/agents/${a.id}`}
    />
  );
}
