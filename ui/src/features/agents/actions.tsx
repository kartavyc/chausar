import {
  Archive,
  ArchiveRestore,
  ArrowDown,
  ArrowUp,
  Bell,
  CirclePause,
  CirclePlay,
  Copy,
  Eye,
  EyeOff,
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
import { useId, useState, type RefObject } from "react";
import { type Agent, useAction, useCurrentServer, useHasAll, useOperations, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { Button, Dialog, ErrorNote, Field, Input, confirm, toast, type MenuItem } from "@/kit";
import { useAgentAccess, useCan, useOwner } from "@/shell/role";
import { go } from "@/shell/router";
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
} & ({ view: "history" | "group" | "copy" } | { view: "remove"; serverId: string; sidebar: boolean });

export function useAgentActions(detail = false) {
  const can = useCan();
  const access = useAgentAccess();
  const role = useOwner();
  const owner = role === true;
  const workspace = useWorkspace().id;
  const [panel, show] = useState<Panel>();
  const id = panel?.agent.workspace_id === workspace ? panel.agent.id : undefined;
  const close = () => show(undefined);
  const openAgent = useAgentWindow();
  const copyLink = useCopyChatLink();
  const hasLink = useHasAll(["agents.get", "workspaces.list"]) && can("agents.get");
  const update = useAction("agents.update");
  const pause = useAction("agents.pause");
  const resume = useAction("agents.resume");
  const archive = useAction("agents.archive");
  const restore = useAction("agents.restore");
  const server = useCurrentServer();
  const status = useHasAll(["agents.removal_status"]);
  // Once the device loses access, restoring it must not reopen the previous review.
  if (panel && (!id || (panel.view === "remove" && (!owner || panel.serverId !== server.id))))
    show(undefined);
  const mayCopy = owner && can("agents.duplicate") && can("agents.get");
  const history =
    useHasAll(["conversations.list", "conversations.get", "messages.list"]) &&
    can("conversations.list") &&
    can("conversations.get") &&
    can("messages.list");
  const properties = (
    useOperations().data?.get("agents.update")?.input_schema as
      { properties?: Record<string, unknown> } | undefined
  )?.properties;
  const mayUpdate = (id: string) => can("agents.update") && access([id], "manage");
  const allowChat = (id: string) =>
    can("messages.send") && can("conversations.create") && access([id], "chat");
  function removalAction(agent: Agent, returnTo: () => RefObject<HTMLElement | null>, sidebar = false) {
    if (
      agent.lead ||
      !owner ||
      agent.workspace_id !== workspace ||
      !access([agent.id], "manage") ||
      !can("agents.remove")
    )
      return false;
    return {
      label: t("Delete"),
      icon: Trash2,
      danger: true,
      onSelect: () => show({ agent, view: "remove", serverId: server.id, sidebar, returnTo: returnTo() }),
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
      admin &&
        !a.lead && {
          label: a.hidden ? t("Show in the list") : t("Keep out of the list"),
          icon: a.hidden ? Eye : EyeOff,
          onSelect: () => update.mutate({ id, hidden: !a.hidden }),
        },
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
      !a.lead &&
        (present
          ? manages &&
            can("agents.archive") && {
              label: a.run_id ? t("Archive and stop work") : t("Archive"),
              icon: Archive,
              onSelect: () => {
                if (!a.run_id) archive.mutate({ id });
                else
                  void confirm({
                    title: t("Archive {name}?", { name: agentName(a) }),
                    about: t("This stops current work. Chats and completed results stay."),
                    action: t("Archive and stop work"),
                    danger: true,
                  }).then((yes) => yes && archive.mutate({ id }));
              },
            }
          : owner &&
            can("agents.restore") && {
              label: t("Bring back"),
              icon: ArchiveRestore,
              onSelect: () => restore.mutate({ id }),
            }),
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
        can("agents.get") && {
          label: t("Edit details"),
          icon: Settings2,
          onSelect: () => go("/agents/" + id + "?tab=details"),
        },
      "separator",
      a.state === "paused"
        ? owner &&
          can("agents.resume") && {
            label: t("Resume"),
            icon: CirclePlay,
            onSelect: () => resume.mutate({ id }),
          }
        : present &&
          manages &&
          can("agents.pause") && {
            label: t("Pause"),
            icon: CirclePause,
            onSelect: () => pause.mutate({ id }),
          },
      admin && {
        label: t("Notifications"),
        icon: Bell,
        onSelect: () => go("/agents/" + encodeURIComponent(id) + "?tab=preferences"),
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
    removalAction,
    historyAction,
    openAgent,
    allowChat,
    panels:
      panel &&
      id &&
      (panel.view === "history" && history && access([id], "view") ? (
        <AgentHistory key={id} {...panel} close={close} />
      ) : panel.view === "copy" && mayCopy ? (
        <CopyAgent key={JSON.stringify([server.id, workspace, id])} {...panel} close={close} />
      ) : panel.view === "group" && mayUpdate(id) ? (
        <Group key={id} {...panel} close={close} />
      ) : panel.view === "remove" &&
        owner &&
        can("agents.remove") &&
        access([id], "manage") &&
        panel.serverId === server.id ? (
        <RemoveAgent
          key={JSON.stringify([server.id, workspace, id])}
          agent={panel.agent}
          returnTo={panel.returnTo}
          close={close}
          onRemoved={() => {
            close();
            if (status) toast(t("Agent deleted. Check deletion details in Agents."));
            if (!panel.sidebar || location.pathname === "/agents/" + id) go("/agents", { replace: true });
          }}
        />
      ) : null),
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
