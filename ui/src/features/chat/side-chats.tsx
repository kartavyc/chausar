import { ArrowLeft, ArrowRight, Clock3 } from "lucide-react";
import { Fragment, useState } from "react";
import { type Agent, type Conversation, useAction, useCurrentServer, useOp } from "@/engine";
import { agentName, cleanText } from "@/features/agents/names";
import { useWho } from "@/features/agents/use-agents";
import { t, tn } from "@/i18n";
import { Button, ContextMenu, Dialog, ErrorNote, Field, Input, Select, cx, store, useStore } from "@/kit";
import { closePanel, openPanel } from "@/shell/panel";
import { useMay } from "@/shell/role";
import { Link, usePlace } from "@/shell/router";

/** A saved conversation, separate from both temporary questions and task-owned work chats. */
export function NewSideChat({
  chat,
  agents,
  close,
}: {
  chat: Conversation;
  agents: Agent[];
  close: () => void;
}) {
  const [name, rename] = useState("");
  const [agent, choose] = useState(agents.length === 1 ? agents[0]?.id : undefined);
  const create = useAction("conversations.create", { quiet: true });
  const valid = !!name.trim() && agents.some((a) => a.id === agent);
  return (
    <Dialog
      open
      title={t("New side chat")}
      width="sm"
      onOpenChange={(open) => !open && !create.isPending && close()}
      actions={
        <>
          <Button disabled={create.isPending} onClick={close}>
            {t("Cancel")}
          </Button>
          <Button kind="primary" form="new-side-chat" type="submit" disabled={!valid} busy={create.isPending}>
            {t("Open side chat")}
          </Button>
        </>
      }
    >
      <form
        id="new-side-chat"
        className="grid gap-3"
        onSubmit={(e) => {
          e.preventDefault();
          if (!valid || !agent || create.isPending) return;
          create.mutate(
            { kind: "side", parent_id: chat.id, agent_ids: [agent], title: name.trim() },
            {
              onSuccess: (side) => {
                close();
                openPanel("conversation", side.id);
              },
            },
          );
        }}
      >
        <p className="text-sm text-fg2">
          {t(
            "This chat is saved in the workspace. It starts with the agent’s settings and has its own AI choice and queue.",
          )}
        </p>
        <Field label={t("Name")}>
          <Input autoFocus maxLength={120} value={name} onChange={(e) => rename(e.target.value)} />
        </Field>
        <Field label={t("Choose an agent")}>
          <Select
            value={agent}
            onChange={choose}
            options={agents.map((a) => ({ value: a.id, label: agentName(a) }))}
          />
        </Field>
        {create.error && <ErrorNote error={create.error} />}
      </form>
    </Dialog>
  );
}

const tabOrder = store<Partial<Record<string, string[]>>>("chausar.side-tab-order", {});

export function SideChats({ chat }: { chat: Conversation }) {
  const allowed = useMay("conversations.list");
  const panel = usePlace().query.get("panel");
  const list = useOp(
    "conversations.list",
    {},
    {
      enabled: allowed,
      topics: ["messages", "runs", "queued_messages"],
    },
  );
  const parent = chat.kind === "side" ? chat.parent_id : chat.id;
  const scope = JSON.stringify([useCurrentServer().id, chat.workspace_id, useWho().self, parent]);
  const saved = useStore(tabOrder, (value) => value[scope]);
  if (!allowed || !parent) return null;
  const positions = new Map(saved?.map((id, i) => [id, i]));
  const position = (id: string) => positions.get(id) ?? Number.MAX_SAFE_INTEGER;
  const sides = (list.data ?? [])
    .filter(
      (c) =>
        c.workspace_id === chat.workspace_id &&
        c.kind === "side" &&
        c.parent_id === parent &&
        c.state !== "archived",
    )
    .sort(
      (a, b) =>
        Number(b.pinned) - Number(a.pinned) ||
        position(a.id) - position(b.id) ||
        a.created_at - b.created_at ||
        a.id.localeCompare(b.id),
    );
  const move = (index: number, next: number) => {
    const ids = sides.map((s) => s.id);
    ids.splice(next, 0, ...ids.splice(index, 1));
    tabOrder.set((orders) => ({ ...orders, [scope]: ids }));
  };
  if (!sides.length && chat.kind !== "side") return null;
  return (
    <nav
      aria-label={t("Side chats")}
      className="flex shrink-0 items-center gap-2 overflow-x-auto border-b border-line px-3 py-1 text-sm"
    >
      {chat.kind === "side" && (
        <Link className="shrink-0 rounded-md px-2 py-1 hover:bg-hover" to={`/chat/${parent}`}>
          {t("Main chat")}
        </Link>
      )}
      {sides.map((s, i) => {
        const name = cleanText(s.title) || t("On the side");
        const status = [
          s.state === "paused" && t("Paused"),
          s.active.length > 0 && t("In progress"),
          s.queued > 0 && tn(s.queued, "1 queued message", "{n} queued messages"),
        ]
          .filter(Boolean)
          .join(" · ");
        const label = [name, status, s.next_ai && t("AI change scheduled")].filter(Boolean).join(" · ");
        const shown = panel === "conversation:" + s.id;
        const tab = (
          <button
            type="button"
            title={label}
            aria-current={s.id === chat.id ? "page" : undefined}
            aria-label={label}
            aria-expanded={s.id !== chat.id ? shown : undefined}
            className={cx(
              "flex shrink-0 items-center gap-1.5 rounded-md px-2 py-1 hover:bg-hover touch:min-h-10",
              shown || s.id === chat.id ? "font-medium bg-hover text-fg" : "text-fg2",
            )}
            disabled={s.id === chat.id}
            onClick={() => (shown ? closePanel() : openPanel("conversation", s.id))}
          >
            <bdi className="max-w-40 truncate">{name}</bdi>
            {status && <span className="text-xs text-fg2">{status}</span>}
            {s.next_ai && <Clock3 size={14} aria-hidden />}
          </button>
        );
        return sides.length > 1 && s.id !== chat.id ? (
          <ContextMenu
            key={s.id}
            items={[
              {
                label: t("Move tab left"),
                icon: ArrowLeft,
                disabled: sides[i - 1]?.pinned !== s.pinned,
                onSelect: () => move(i, i - 1),
              },
              {
                label: t("Move tab right"),
                icon: ArrowRight,
                disabled: sides[i + 1]?.pinned !== s.pinned,
                onSelect: () => move(i, i + 1),
              },
            ]}
          >
            {tab}
          </ContextMenu>
        ) : (
          <Fragment key={s.id}>{tab}</Fragment>
        );
      })}
    </nav>
  );
}
