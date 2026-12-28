import { useQueryClient } from "@tanstack/react-query";
import { Bell, BellOff } from "lucide-react";
import { useLayoutEffect, useRef, useState } from "react";
import type { Agent, Me, Notify } from "@/contracts";
import { asError, EngineError, useEngine, useOperations, type Engine } from "@/engine";
import { notifyWords } from "@/features/agents/notification-level";
import { t } from "@/i18n";
import { toast, toastError, type MenuItem } from "@/kit";
import { agentAccess } from "./role";

type Scope = { workspace: string; reader: Me; supported: boolean };
type MutedRevisions = ReadonlyMap<string, number>;
type Change = { id: string; expected_notify: Notify; notify: Notify };

function canChange(scope: Scope | undefined, agentId: string): scope is Scope {
  return (
    !!scope?.supported &&
    scope.reader.role === "owner" &&
    (!scope.reader.workspaces || scope.reader.workspaces.includes(scope.workspace)) &&
    agentAccess(scope.reader, [agentId], "manage")
  );
}

export function sidebarNotificationChange(
  scope: Scope | undefined,
  agent: Agent,
  remembered: MutedRevisions,
): Change | undefined {
  if (
    !canChange(scope, agent.id) ||
    agent.workspace_id !== scope.workspace ||
    agent.state === "archived" ||
    agent.hidden
  )
    return;

  const expected_notify = agent.notify ?? "needs_you";
  // Restore everything only for the unchanged profile this menu put on mute.
  const revision = remembered.get(agent.id);
  const notify =
    expected_notify !== "nothing"
      ? "nothing"
      : revision !== undefined && revision === agent.updated_at
        ? "everything"
        : "needs_you";
  return { id: agent.id, expected_notify, notify };
}

function changed() {
  return new EngineError({
    code: "conflict",
    message: t("The agent’s notification level changed. Check the menu before trying again."),
  });
}

export async function applySidebarNotificationChange(
  engine: Pick<Engine, "call" | "status">,
  getScope: () => Scope | undefined,
  change: Change,
  remembered: MutedRevisions,
  signal: AbortSignal,
) {
  const scope = getScope();
  if (!canChange(scope, change.id) || signal.aborted || engine.status.state !== "online") return;
  const { workspace } = scope;
  const current = await engine.call("agents.get", { id: change.id }, { workspace, signal });
  const live = getScope();
  if (
    signal.aborted ||
    !live ||
    live.workspace !== workspace ||
    live.reader.device_id !== scope.reader.device_id ||
    engine.status.state !== "online"
  )
    return;
  const reviewed = sidebarNotificationChange(live, current, remembered);
  if (
    reviewed?.id !== change.id ||
    reviewed.expected_notify !== change.expected_notify ||
    reviewed.notify !== change.notify
  )
    throw changed();

  // The engine still checks the actor and the old level in the write transaction.
  const saved = await engine.call("agents.update", change, { workspace, signal });
  if (saved.id !== change.id || saved.workspace_id !== workspace || saved.notify !== change.notify)
    throw changed();
  return saved;
}

export function useSidebarAgentNotifications(workspace: string, reader: Me) {
  const engine = useEngine();
  const client = useQueryClient();
  const operations = useOperations();
  const input = operations.data?.get("agents.update")?.input_schema as
    { properties?: Record<string, unknown> } | undefined;
  const supported =
    !operations.error && !!operations.data?.has("agents.get") && !!input?.properties?.expected_notify;
  const scope = { workspace, reader, supported };
  const live = useRef<Scope | undefined>(undefined);
  useLayoutEffect(() => {
    live.current = { workspace, reader, supported };
    return () => {
      live.current = undefined;
    };
  }, [workspace, reader, supported]);

  // This memory belongs to the mounted sidebar for the current login and workspace.
  const [remembered, remember] = useState<MutedRevisions>(() => new Map());
  const [busy, setBusy] = useState(false);
  const pending = useRef<AbortController | null>(null);
  useLayoutEffect(() => () => pending.current?.abort(), [engine, workspace]);

  async function toggle(agent: Agent, change: Change) {
    if (pending.current || !sidebarNotificationChange(live.current, agent, remembered)) return;
    const controller = new AbortController();
    pending.current = controller;
    const { signal } = controller;
    setBusy(true);
    try {
      const saved = await applySidebarNotificationChange(
        engine,
        () => live.current,
        change,
        remembered,
        signal,
      );
      if (!saved || signal.aborted) return;
      remember((previous) => {
        const next = new Map(previous);
        if (change.expected_notify === "everything") next.set(agent.id, saved.updated_at);
        else next.delete(agent.id);
        return next;
      });
      toast(saved.notify === "nothing" ? t("Agent notifications muted") : t("Agent notifications unmuted"));
    } catch (error) {
      if (signal.aborted) return;
      const problem = asError(error);
      if (problem.code !== "cancelled") toastError(problem.code === "conflict" ? changed() : problem);
    } finally {
      if (!signal.aborted) {
        await Promise.all([
          client.invalidateQueries({ queryKey: ["agents.list", workspace] }),
          client.invalidateQueries({ queryKey: ["agents.get", workspace, { id: agent.id }] }),
        ]);
      }
      pending.current = null;
      if (!signal.aborted) setBusy(false);
    }
  }

  return (agent: Agent): MenuItem => {
    const change = sidebarNotificationChange(scope, agent, remembered);
    if (!change) return false;
    const mute = change.notify === "nothing";
    const choice = t(notifyWords[mute ? change.expected_notify : change.notify].title);
    return {
      label: mute ? t("Mute agent notifications") : t("Unmute agent notifications"),
      hint: mute ? t("Saved choice · {choice}", { choice }) : t("Muted · Restore {choice}", { choice }),
      icon: mute ? BellOff : Bell,
      disabled: busy,
      onSelect: () => void toggle(agent, change),
    };
  };
}
