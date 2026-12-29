import {
  ArrowDown,
  ArrowUp,
  Bell,
  CirclePause,
  CirclePlay,
  Copy,
  FolderInput,
  History,
  MessageSquarePlus,
  PanelsTopLeft,
  Pin,
  PinOff,
  Settings2,
  SquareCode,
  Trash2,
} from "lucide-react";
import { useId, useLayoutEffect, useRef, useState, type RefObject } from "react";
import {
  type Agent,
  asError,
  useAction,
  useCall,
  useCurrentServer,
  useHasAll,
  useOp,
  useOperations,
  useWorkspace,
} from "@/engine";
import { t } from "@/i18n";
import { Button, Dialog, ErrorNote, Field, Input, toast, type MenuItem } from "@/kit";
import { useAgentAccess, useCan, useOwner } from "@/shell/role";
import { go, match, usePlace, type Place } from "@/shell/router";
import { useAgentListActions } from "./list-actions";
import { openAgentSettings, profilePath } from "./settings-route";
import { useAgentWindow } from "@/features/chat/dock-target";
import { useCopyChatLink } from "@/features/chat/copy-chat-link";
import { canCopyAgentId, copyAgentId } from "./agent-id";
import { agentName } from "./names";
import { CopyAgent } from "./copy-agent";
import { AgentHistory } from "./history";
import { RemoveAgent } from "./remove-agent";
import { useAgents } from "./use-agents";

type Move = { up?: () => void; down?: () => void };
type Panel = {
  agent: Agent;
  returnTo: RefObject<HTMLElement | null>;
} & (
  { view: "history" | "group" | "copy" } | { view: "remove"; serverId: string; beside: boolean; place: Place }
);

export function useAgentActions(detail = false, onListChange?: (id: string) => void) {
  const can = useCan();
  const access = useAgentAccess();
  const workspace = useWorkspace().id;
  const reader = useOp("people.me", {}, { topics: ["devices", "workspaces"] }).data;
  const owner =
    useOwner() === true && !!reader && (!reader.workspaces || reader.workspaces.includes(workspace));
  const [panel, show] = useState<Panel>();
  const id = panel?.agent.workspace_id === workspace ? panel.agent.id : undefined;
  const close = () => show(undefined);
  const openAgent = useAgentWindow();
  const copyLink = useCopyChatLink();
  const hasLink = useHasAll(["agents.get", "workspaces.list"]) && can("agents.get");
  const update = useAction("agents.update");
  const pause = useAction("agents.pause");
  const resume = useAction("agents.resume");
  const list = useAgentListActions(onListChange);
  const call = useCall();
  const place = usePlace();
  const here = useRef<Place | null>(null);
  useLayoutEffect(() => {
    here.current = owner ? place : null;
    return () => {
      here.current = null;
    };
  }, [place, call, owner]);
  const server = useCurrentServer();
  const status = useHasAll(["agents.removal_status"]);
  const operations = useOperations();
  const available = (op: string) => !operations.error && !!operations.data?.has(op) && can(op);
  const canRemove = (id: string) =>
    owner &&
    available("agents.get") &&
    available("agents.remove") &&
    available("agents.remove_preview") &&
    access([id], "manage");
  // Once the device loses access, restoring it must not reopen the previous review.
  if (
    panel &&
    (!id ||
      (panel.view === "remove" && (!canRemove(id) || panel.serverId !== server.id || panel.place !== place)))
  )
    show(undefined);
  const mayCopy = owner && can("agents.duplicate") && can("agents.get");
  const history =
    useHasAll(["conversations.list", "conversations.get", "messages.list"]) &&
    can("conversations.list") &&
    can("conversations.get") &&
    can("messages.list");
  const properties = (
    operations.data?.get("agents.update")?.input_schema as
      { properties?: Record<string, unknown> } | undefined
  )?.properties;
  const mayUpdate = (id: string) => available("agents.update") && access([id], "manage");
  const allowChat = (id: string) =>
    can("messages.send") && can("conversations.create") && access([id], "chat");
  async function removed(id: string, beside: boolean) {
    if (here.current !== place) return;
    close();
    onListChange?.(id);
    if (status) toast(t("Agent deleted. Check deletion details in Agents."));
    const leave = () => go("/agents", { replace: true });
    if (!beside || place.path === profilePath(id)) return leave();
    const chat = match("/chat/:id", place.path)?.id;
    // A private chat may have gone with the agent. Shared and linked chats can survive.
    if (chat && chat !== "new" && chat !== "people" && available("conversations.get")) {
      try {
        await call("conversations.get", { id: chat });
      } catch (error) {
        if (here.current === place && asError(error).code === "not_found") leave();
        return;
      }
    }
    if (here.current !== place) return;
    const query = new URLSearchParams(place.query);
    if (query.get("panel") === "agent-settings:" + id || query.get("panel") === "agent:" + id)
      query.delete("panel");
    if (place.path === "/chat" && query.get("agent") === id) query.delete("agent");
    // Leave the draft's original recipients intact so NewChat can ask the owner to review them.
    if (query.toString() === place.query.toString()) return;
    go(place.path + (query.size ? "?" + query : ""), { replace: true });
  }
  function removalAction(agent: Agent, returnTo: () => RefObject<HTMLElement | null>, beside = false) {
    if (agent.lead || agent.workspace_id !== workspace || !canRemove(agent.id)) return false;
    return {
      label: t("Delete"),
      icon: Trash2,
      danger: true,
      onSelect: () =>
        show({ agent, view: "remove", serverId: server.id, beside, place, returnTo: returnTo() }),
    };
  }
  function historyAction(agent: Agent, returnTo: () => RefObject<HTMLElement | null>) {
    return (
      history &&
      agent.workspace_id === workspace &&
      access([agent.id], "view") && {
        label: t("Chat history"),
        icon: History,
        onSelect: () => show({ agent, view: "history", returnTo: returnTo() }),
      }
    );
  }
  function actions(
    a: Agent,
    returnTo: () => RefObject<HTMLElement | null>,
    from?: Move | "sidebar",
  ): MenuItem[] {
    if (a.workspace_id !== workspace || !access([a.id], "view")) return [];
    const sidebar = from === "sidebar";
    const move = sidebar ? undefined : from;
    const id = a.id;
    const present = a.state !== "archived";
    const change = present && mayUpdate(id);
    const manages = access([id], "manage");
    const talk = present && !a.hidden;
    const admin = change && owner;
    const organisation: MenuItem[] = [
      !sidebar &&
        change &&
        !!properties?.expected_folder && {
          label: t("Move to group"),
          icon: FolderInput,
          onSelect: () => show({ agent: a, view: "group", returnTo: returnTo() }),
        },
      !sidebar &&
        change &&
        !a.lead && {
          label: a.pinned ? t("Unpin") : t("Keep at the top"),
          icon: a.pinned ? PinOff : Pin,
          onSelect: () => update.mutate({ id, pinned: !a.pinned }),
        },
      move?.up && { label: t("Move up"), icon: ArrowUp, onSelect: move.up },
      move?.down && { label: t("Move down"), icon: ArrowDown, onSelect: move.down },
      list.visibilityAction(a),
    ];
    const management: MenuItem[] = [
      !sidebar &&
        present &&
        mayCopy && {
          label: t("Make a copy"),
          icon: Copy,
          onSelect: () => show({ agent: a, view: "copy", returnTo: returnTo() }),
        },
      !sidebar &&
        canCopyAgentId() && {
          label: t("Copy agent ID"),
          icon: SquareCode,
          onSelect: () => void copyAgentId(id),
        },
      list.archiveAction(a, returnTo, sidebar),
      (detail || sidebar) && removalAction(a, returnTo, sidebar),
    ];
    return [
      ...(!sidebar && talk && a.workspace_id === workspace && hasLink && access([id], "view")
        ? copyLink(id)
        : []),
      historyAction(a, returnTo),
      !sidebar &&
        talk &&
        allowChat(id) && {
          label: t("New chat"),
          icon: MessageSquarePlus,
          onSelect: () => go("/chat/new?with=" + encodeURIComponent(id)),
        },
      openAgent &&
        talk &&
        a.state === "active" && {
          label: t("Open in agent window"),
          icon: PanelsTopLeft,
          onSelect: () => openAgent(id),
        },
      !detail &&
        change &&
        available("agents.get") && {
          label: t("Edit details"),
          icon: Settings2,
          onSelect: () =>
            sidebar && owner ? openAgentSettings(id, "about") : go(profilePath(id) + "?tab=details"),
        },
      "separator",
      a.state === "paused"
        ? owner &&
          manages &&
          available("agents.resume") && {
            label: t("Resume"),
            icon: CirclePlay,
            onSelect: () => resume.mutate({ id }),
          }
        : present &&
          manages &&
          available("agents.pause") && {
            label: t("Pause"),
            icon: CirclePause,
            onSelect: () => pause.mutate({ id }),
          },
      admin &&
        available("agents.get") && {
          label: t("Notifications"),
          icon: Bell,
          onSelect: () =>
            sidebar ? openAgentSettings(id, "notifications") : go(profilePath(id, "notifications")),
        },
      sidebar &&
        owner &&
        manages &&
        available("agents.get") && {
          label: t("Manage agent"),
          icon: Settings2,
          onSelect: () => openAgentSettings(id, "manage"),
        },
      ...(!detail ? organisation : []),
      "separator",
      ...(detail || sidebar
        ? management
        : management.filter(Boolean).length > 1
          ? [{ label: t("Manage agent"), icon: Settings2, items: management }]
          : management),
    ];
  }
  return {
    actions,
    visibilityAction: list.visibilityAction,
    archiveAction: list.archiveAction,
    removalAction,
    historyAction,
    openAgent,
    allowChat,
    panels:
      list.dialog ??
      (panel &&
        id &&
        (panel.view === "history" && history && access([id], "view") ? (
          <AgentHistory key={id} {...panel} close={close} />
        ) : panel.view === "copy" && mayCopy ? (
          <CopyAgent key={JSON.stringify([server.id, workspace, id])} {...panel} close={close} />
        ) : panel.view === "group" && mayUpdate(id) ? (
          <Group key={id} {...panel} close={close} />
        ) : panel.view === "remove" &&
          canRemove(id) &&
          panel.place === place &&
          panel.serverId === server.id ? (
          <RemoveAgent
            key={JSON.stringify([server.id, workspace, id])}
            agent={panel.agent}
            returnTo={panel.returnTo}
            close={close}
            onRemoved={() => void removed(id, panel.beside)}
          />
        ) : null)),
  };
}

function Group({ agent, returnTo, close }: Panel & { close: () => void }) {
  const { query, byId } = useAgents();
  const op = useAction("agents.update", { quiet: true });
  const previous = agent.folder ?? "";
  const [next, change] = useState(previous);
  const list = useId();
  const options = Array.from(
    new Set((query.data ?? []).flatMap((a) => (a.folder && a.state !== "archived" ? [a.folder] : []))),
  ).sort();
  const latest = byId.get(agent.id);
  const stale = !latest || latest.state === "archived" || (latest.folder ?? "") !== previous;
  const disabled = stale || next.trim() === previous || op.isPending;
  function save() {
    if (!disabled)
      op.mutate({ id: agent.id, folder: next.trim(), expected_folder: previous }, { onSuccess: close });
  }
  return (
    <Dialog
      open
      title={t("Move to group")}
      about={agentName(agent)}
      returnTo={returnTo}
      onOpenChange={(v) => !v && close()}
      actions={
        <>
          <Button onClick={close}>{t("Cancel")}</Button>
          <Button kind="primary" busy={op.isPending} disabled={disabled} onClick={save}>
            {t("Save")}
          </Button>
        </>
      }
    >
      <form
        onSubmit={(e) => {
          e.preventDefault();
          save();
        }}
      >
        <Field
          label={t("Group")}
          hint={t("Choose an existing group or type a new name. Leave blank to remove the group.")}
        >
          <Input
            list={list}
            value={next}
            autoFocus
            onChange={(e) => change(e.target.value)}
            disabled={op.isPending}
          />
        </Field>
        <datalist id={list}>
          {options.map((name) => (
            <option key={name} value={name} />
          ))}
        </datalist>
      </form>
      {stale && (
        <p className="mt-3 text-sm text-wait-strong" role="alert">
          {t("This agent changed. Reopen its menu to review the group.")}
        </p>
      )}
      {op.error && <ErrorNote error={op.error} />}
    </Dialog>
  );
}
