import type { Agent, RoutineRow } from "@/contracts";
import { EngineError, type useCall } from "@/engine";
import { t } from "@/i18n";
import type { Detail, Installed } from "./words";

export function repeats(r: RoutineRow, a: Agent) {
  return (
    r.workspace_id === a.workspace_id &&
    "prompt" in r.do &&
    !r.do.conversation_id &&
    r.state !== "finished" &&
    r.state !== "removed" &&
    !r.schedule.at &&
    (r.do.agent_id ? r.do.agent_id === a.id : a.lead)
  );
}

export function templateSchedule(d: Detail) {
  const friday = d.identity.kind === "built_in" && d.id === "weekly-reporter";
  return friday
    ? { cron: "0 17 * * 5", label: t("Fridays at 5 pm") }
    : { cron: "0 9 * * 1-5", label: t("Weekdays at 9 am") };
}

// The owner can include the reviewed example as a paused draft. A failed second
// step leaves a usable installation. Never retry a write or edit an existing routine.
export async function saveTemplateRoutine(
  call: ReturnType<typeof useCall>,
  d: Detail,
  x: Installed,
  workspace: string,
  prompt: string,
  signal: AbortSignal,
) {
  const changed = () =>
    new EngineError({
      code: "conflict",
      message: t("The installation or agent changed. Reopen the package to review it."),
    });
  const items = x.items.filter((item) => item.kind === "agent");
  const id = items[0]?.id;
  if (
    !id ||
    items.length !== 1 ||
    d.kind !== "agent" ||
    x.kind !== "agent" ||
    x.id !== d.id ||
    d.installed ||
    d.identity.kind !== "built_in" ||
    d.source.id !== "chausar" ||
    !d.content ||
    x.version !== d.version ||
    x.health.state === "broken"
  )
    throw changed();
  const [me, agent, page, routines] = await Promise.all([
    call("people.me", {}, signal),
    call("agents.get", { id }, signal),
    call("market.get", { kind: "agent", id: d.id, source: d.source.id }, signal),
    call("routines.list", {}, signal),
  ]);
  signal.throwIfAborted();
  if (
    me.role !== "owner" ||
    agent.workspace_id !== workspace ||
    agent.id !== id ||
    agent.hidden ||
    agent.state !== "active" ||
    agent.origin !== "market:agent/" + d.id ||
    page.kind !== d.kind ||
    page.id !== d.id ||
    page.source.id !== d.source.id ||
    page.identity.kind !== "built_in" ||
    page.content !== d.content ||
    page.blocked.length ||
    page.installed?.installation !== x.installation ||
    page.installed.version !== x.version
  )
    throw changed();
  if (routines.some((r) => repeats(r, agent))) return "existing";
  const saved = await call("routines.save", {
    title: agent.name,
    schedule: { cron: templateSchedule(d).cron },
    do: { agent_id: id, prompt },
    paused: true,
    only_if_new: true,
    quiet: true,
    catch_up: "skip",
  });
  if (
    saved.state !== "paused" ||
    saved.workspace_id !== workspace ||
    !("prompt" in saved.do) ||
    saved.do.agent_id !== id
  )
    throw changed();
  return "paused";
}
