import { useQueryClient } from "@tanstack/react-query";
import { Archive, ArchiveRestore, Eye, EyeOff } from "lucide-react";
import { useLayoutEffect, useRef, useState, type RefObject } from "react";
import type { Agent, Me } from "@/contracts";
import { asError, useCall, useOp, useOperations, useStatus, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { Button, Dialog, toast, toastError } from "@/kit";
import { agentAccess, may } from "@/shell/role";
import { usePlace, type Place } from "@/shell/router";
import { agentName } from "./names";

type Change = "hide" | "show" | "archive" | "restore";
type Review = { agent: Agent; returnTo: RefObject<HTMLElement | null>; place: Place };
type Scope = { workspace: string; reader?: Me; operations?: ReadonlyMap<string, unknown> };

export function canChangeList(scope: Scope, agent: Agent, change: Change) {
  const { workspace, reader, operations } = scope;
  const op = change === "archive" || change === "restore" ? "agents." + change : "agents.update";
  if (
    !reader ||
    agent.workspace_id !== workspace ||
    agent.lead ||
    (reader.workspaces && !reader.workspaces.includes(workspace)) ||
    !agentAccess(reader, [agent.id], "manage") ||
    !operations?.has("agents.get") ||
    !operations.has(op) ||
    !may(reader, "agents.get") ||
    !may(reader, op) ||
    (change !== "archive" && reader.role !== "owner")
  )
    return false;
  if (change === "restore") return agent.state === "archived";
  return agent.state !== "archived" && (change === "archive" || agent.hidden === (change === "show"));
}

// These operations accept only an ID (and the new visibility). Never act on a
// different snapshot after a menu or archive review has been left open.
function sameListTarget(before: Agent, current: Agent) {
  return (
    before.id === current.id &&
    before.workspace_id === current.workspace_id &&
    before.name === current.name &&
    before.hidden === current.hidden &&
    before.state === current.state &&
    before.updated_at === current.updated_at &&
    (before.run_id ?? null) === (current.run_id ?? null) &&
    before.lead === current.lead
  );
}

export function useAgentListActions(onChanged?: (id: string) => void) {
  const call = useCall();
  const client = useQueryClient();
  const place = usePlace();
  const workspace = useWorkspace().id;
  const me = useOp("people.me", {}, { topics: ["devices", "workspaces"] });
  const online = useStatus().state === "online";
  const ops = useOperations();
  const reader = online && !me.error ? me.data : undefined;
  const scope = { workspace, reader, operations: ops.error ? undefined : ops.data };
  const [review, setReview] = useState<Review>();
  const [busy, setBusy] = useState(false);
  const pending = useRef<AbortController | null>(null);
  const live = useRef<Scope | null>(null);
  useLayoutEffect(() => {
    live.current = scope;
    return () => {
      live.current = null;
    };
  });
  useLayoutEffect(() => () => pending.current?.abort(), [call, place, reader?.device_id, reader?.role]);
  if (review && (review.place !== place || !canChangeList(scope, review.agent, "archive")))
    setReview(undefined);

  async function changeList(agent: Agent, change: Change) {
    if (pending.current || !live.current || !canChangeList(live.current, agent, change)) return;
    const controller = new AbortController();
    const { signal } = controller;
    pending.current = controller;
    setBusy(true);
    const { id } = agent;
    let changed = false;
    try {
      const current = await call("agents.get", { id }, signal);
      if (signal.aborted || !live.current) return;
      if (!sameListTarget(agent, current) || !canChangeList(live.current, current, change)) {
        toast(t("This agent changed. Open its menu again before continuing."));
        return;
      }
      if (change === "archive") await call("agents.archive", { id }, signal);
      else if (change === "restore") await call("agents.restore", { id }, signal);
      else await call("agents.update", { id, hidden: change === "hide" }, signal);
      changed = true;
      if (!signal.aborted && change === "hide")
        toast(t("It still works and keeps its history. Find it under hidden agents."));
    } catch (error) {
      if (!signal.aborted) toastError(asError(error));
    } finally {
      pending.current = null;
      setReview(undefined);
      setBusy(false);
      const refreshed = client.invalidateQueries({ queryKey: ["agents.list", workspace] });
      void client.invalidateQueries({ queryKey: ["agents.get", workspace, { id }] });
      if (changed && onChanged) {
        await refreshed;
        if (!signal.aborted && live.current?.workspace === workspace) onChanged(id);
      }
    }
  }
  function visibilityAction(a: Agent) {
    const change = a.hidden ? "show" : "hide";
    return (
      canChangeList(scope, a, change) && {
        label: a.hidden ? t("Show in the list") : t("Keep out of the list"),
        icon: a.hidden ? Eye : EyeOff,
        disabled: busy,
        onSelect: () => void changeList(a, change),
      }
    );
  }
  function archiveAction(a: Agent, returnTo: () => RefObject<HTMLElement | null>, reviewIdle = false) {
    if (a.state === "archived")
      return (
        canChangeList(scope, a, "restore") && {
          label: t("Bring back"),
          icon: ArchiveRestore,
          disabled: busy,
          onSelect: () => void changeList(a, "restore"),
        }
      );
    return (
      canChangeList(scope, a, "archive") && {
        label: a.run_id ? t("Archive and stop work") : t("Archive"),
        icon: Archive,
        disabled: busy,
        onSelect: () => {
          if (a.run_id || reviewIdle) setReview({ agent: a, returnTo: returnTo(), place });
          else void changeList(a, "archive");
        },
      }
    );
  }
  const cancel = () => {
    if (!busy) setReview(undefined);
  };
  return {
    visibilityAction,
    archiveAction,
    dialog: review && (
      <Dialog
        open
        width="sm"
        title={t("Archive {name}?", { name: agentName(review.agent) })}
        returnTo={review.returnTo}
        onOpenChange={(open) => !open && cancel()}
        actions={
          <>
            <Button autoFocus disabled={busy} onClick={cancel}>
              {t("Cancel")}
            </Button>
            <Button kind="danger" busy={busy} onClick={() => void changeList(review.agent, "archive")}>
              {review.agent.run_id ? t("Archive and stop work") : t("Archive")}
            </Button>
          </>
        }
      >
        <p>
          {review.agent.run_id
            ? t("This stops current work. Chats and completed results stay.")
            : t("Chats and completed results stay. You can bring this agent back later.")}
        </p>
      </Dialog>
    ),
  };
}
