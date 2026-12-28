import type { Agent } from "@/contracts";
import { EngineError, type useCall } from "@/engine";
import { hasSkill } from "@/features/agents/skill-access";
import { t } from "@/i18n";
import type { Detail, Installed } from "./words";

type Call = ReturnType<typeof useCall>;
type Tool = { id: string; title: string };

const toolName = /^[a-z][a-z0-9_-]*(?:\.[a-z0-9_-]+)+$/;
const indirect = new Set(["agents.ask", "agents.message", "tasks.delegate", "tools.call", "skills.read"]);
export function reviewedTools(d: Detail, a: Agent): Tool[] {
  const reviewed = new Map<string, string>();
  for (const label of d.powers
    .filter((p) => p.effect === "read" || p.effect === "write")
    .flatMap((p) => p.tools ?? [])) {
    const match = /^(.+) \(([^()]+)\)$/.exec(label);
    if (match && toolName.test(match[2]!)) reviewed.set(match[2]!, match[1]!);
  }
  return (a.tools ?? []).flatMap((id) => {
    const title = reviewed.get(id);
    return title && !indirect.has(id) ? [{ id, title }] : [];
  });
}

export function templateChanged() {
  return new EngineError({
    code: "conflict",
    message: t("The agent or its setup changed. Check the package before running this task."),
  });
}

export async function templateReadiness(call: Call, d: Detail, x: Installed, a: Agent, signal: AbortSignal) {
  const [agent, installation, detail] = await Promise.all([
    call("agents.get", { id: a.id }, signal),
    call("market.installation", { installation: x.installation }, signal),
    call("market.get", { id: d.id, kind: "agent", source: d.source.id }, signal),
  ]);
  if (
    agent.id !== a.id ||
    agent.workspace_id !== a.workspace_id ||
    agent.origin !== "market:agent/" + d.id ||
    agent.state !== "active" ||
    agent.hidden ||
    installation.id !== d.id ||
    installation.kind !== "agent" ||
    installation.installation !== x.installation ||
    installation.version !== x.version ||
    installation.health.state !== "working" ||
    installation.steps.some((s) => !s.done) ||
    !installation.items.some((item) => item.kind === "agent" && item.id === a.id) ||
    detail.id !== d.id ||
    detail.source.id !== d.source.id ||
    detail.version !== x.version ||
    detail.installed?.installation !== x.installation ||
    JSON.stringify(detail.files) !== JSON.stringify(d.files)
  ) {
    throw templateChanged();
  }

  const needs = detail.needs.filter((n) => n.kind === "package");
  const connectors = new Set(detail.needs.filter((n) => n.kind === "connector").map((n) => n.id));
  for (const step of installation.steps) {
    if (step.action === "connect" && step.target) connectors.add(step.target);
  }
  const [installed, connections] = await Promise.all([
    needs.length ? call("market.installed", {}, signal) : undefined,
    connectors.size ? call("connections.list", {}, signal) : undefined,
  ]);
  const accounts = [...connectors].map((id) => {
    const active = connections?.filter(
      (c) =>
        c.workspace_id === a.workspace_id &&
        c.connector === id &&
        c.state === "ready" &&
        !!c.account &&
        !c.orphaned &&
        !c.belongs_to,
    );
    if (!active?.length) throw templateChanged();
    return active
      .map((c) => [c.id, c.account, c.scopes, c.config])
      .sort((a, b) => String(a[0]).localeCompare(String(b[0])));
  });
  const dependencies = await Promise.all(
    needs.map(async (need) => {
      const row = installed?.items.find((p) => p.kind + "/" + p.id === need.id);
      if (!row?.installed || row.installed.health.state !== "working") throw templateChanged();
      const dep = await call("market.installation", { installation: row.installed.installation }, signal);
      if (
        dep.kind + "/" + dep.id !== need.id ||
        dep.installation !== row.installed.installation ||
        dep.version !== row.installed.version ||
        dep.health.state !== "working" ||
        dep.steps.some((s) => !s.done)
      ) {
        throw templateChanged();
      }
      // The current first-task path supports skill dependencies installed for the agent.
      // A different package kind needs its own review and scoped launch path.
      const [item] = dep.items;
      if (dep.kind !== "skill" || dep.items.length !== 1 || item?.kind !== "skill") throw templateChanged();
      const skill = await call("skills.get", { id: item.id }, signal);
      if (
        skill.workspace_id !== a.workspace_id ||
        skill.id !== item.id ||
        skill.origin !== "market:" + need.id ||
        skill.current?.version !== item.version ||
        !hasSkill(agent, skill)
      ) {
        throw templateChanged();
      }
      return { id: skill.id, revision: skill.current!.id, title: need.title, installation: dep.installation };
    }),
  );
  if (
    dependencies.length &&
    !sameIds(
      agent.skills ?? [],
      dependencies.map((s) => s.id),
    )
  ) {
    throw templateChanged();
  }
  const tools = reviewedTools(detail, agent);
  const revision = JSON.stringify([
    installation.installation,
    installation.version,
    agent.copy_revision ?? [agent.instructions, agent.tools, agent.skills, agent.autonomy],
    detail.files,
    accounts,
    dependencies,
    tools.map((tool) => tool.id),
  ]);
  return { tools, dependencies, revision };
}

function sameIds(actual: string[], expected: string[]) {
  return actual.length === expected.length && expected.every((id) => actual.includes(id));
}
