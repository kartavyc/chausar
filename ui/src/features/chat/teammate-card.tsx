import { Check, ClipboardList, UserRoundPlus } from "lucide-react";
import { useLayoutEffect, useRef, useState } from "react";
import { type Agent, type Message, useAction, useHasAll, useWorkspace, useOp } from "@/engine";
import { workspaceName } from "@/engine/workspace-name";
import { agentName, skeleton } from "@/features/agents/names";
import { Face, useAgents } from "@/features/agents/use-agents";
import { t } from "@/i18n";
import { Avatar, Button, Dialog, ErrorNote, Field, Input, Textarea, avatarColours, cx } from "@/kit";
import { useOwner } from "@/shell/role";
import { go } from "@/shell/router";
import { draftStore, useDraftKeys } from "./drafts";
import { type Proposal, validTeammate } from "./teammate";

export default function Teammate({ proposal, message }: { proposal: Proposal; message: Message }) {
  const ws = useWorkspace();
  const owner = useOwner();
  const workspace = workspaceName(ws, useOp("workspaces.list", {}).data);
  const enabled = useHasAll(["agents.create", "agents.list", "conversations.create", "messages.send"]);
  const { byId, query } = useAgents();
  const [review, setReview] = useState(false);
  if (ws.id !== message.workspace_id) return null;
  // A re-opened proposal can lead back to the saved profile, never authorize a task.
  const origin = "chat-proposal:" + message.id;
  const saved = Array.from(byId.values()).find(
    (a) => a.workspace_id === ws.id && a.origin === origin && a.state !== "archived",
  );
  const editable = owner && enabled && ws.state === "active";
  return (
    <section
      aria-label={t("Suggested teammate")}
      className="my-3 max-w-lg overflow-hidden rounded-2xl border border-line bg-surface text-base text-fg"
    >
      <div className="flex min-w-0 items-center gap-3 bg-wash px-4 py-3">
        {saved ? (
          <Face agent={saved} size={44} />
        ) : (
          <Avatar name={proposal.name} color={proposal.color} size={44} />
        )}
        <div className="min-w-0">
          <div className="text-xs font-medium text-fg2">
            {saved ? t("Added to the team") : t("Suggested teammate")}
          </div>
          <div className="text-lg font-semibold wrap-anywhere" dir="auto">
            {agentName(saved ?? proposal)}
          </div>
          <div className="text-sm wrap-anywhere text-fg2" dir="auto">
            {saved ? saved.role : proposal.title}
          </div>
        </div>
      </div>
      {!saved && (
        <div className="space-y-1.5 px-4 pt-3">
          <div className="flex items-center gap-2 text-sm font-medium text-fg2">
            <ClipboardList size={15} aria-hidden />
            {t("First assignment")}
          </div>
          <div className="line-clamp-4 whitespace-pre-wrap wrap-anywhere" dir="auto">
            {proposal.task}
          </div>
        </div>
      )}
      {editable && (
        <div className="flex flex-wrap items-center justify-between gap-2 p-4">
          <span className="min-w-0 truncate text-sm text-mute">{workspace}</span>
          {saved ? (
            <Button size="sm" onClick={() => go("/agents/" + saved.id)}>
              {t("View agent")}
            </Button>
          ) : (
            <Button
              size="sm"
              disabled={!query.isSuccess}
              icon={UserRoundPlus}
              onClick={() => setReview(true)}
            >
              {t("Review teammate")}
            </Button>
          )}
        </div>
      )}
      {editable && review && (
        <Review
          workspace={workspace}
          initial={proposal}
          origin={origin}
          agents={[...byId.values()]}
          close={() => setReview(false)}
        />
      )}
    </section>
  );
}

function Review({
  workspace,
  initial,
  origin,
  agents,
  close,
}: {
  workspace: string;
  initial: Proposal;
  origin: string;
  agents: Agent[];
  close: () => void;
}) {
  const ws = useWorkspace();
  const [p, set] = useState(initial);
  const key = useDraftKeys();
  const create = useAction("agents.create", { quiet: true });
  const chat = useAction("conversations.create", { quiet: true });
  const [issue, setIssue] = useState(false);
  const active = useRef(false);
  const pending = useRef(false);
  useLayoutEffect(() => {
    active.current = true;
    return () => {
      active.current = false;
    };
  }, []);
  const busy = create.isPending || chat.isPending;
  const made = create.data;
  const duplicate =
    !made &&
    agents.some(
      (a) => a.state !== "archived" && (a.origin === origin || skeleton(a.name) === skeleton(p.name)),
    );
  const ready = validTeammate(p) && !duplicate && !issue;
  const save = async () => {
    if (!ready || busy || pending.current) return;
    pending.current = true;
    try {
      // Empty tool or skill lists would implicitly grant broad access. Only
      // the display tool and the normal base capabilities are needed here.
      const a =
        made ??
        (await create.mutateAsync({
          name: p.name.trim(),
          role: p.title.trim(),
          description: p.title.trim(),
          instructions: p.instructions.trim(),
          avatar: { color: p.color },
          autonomy: "suggest",
          tools: ["view.show"],
          skills: ["@none"],
          network: false,
          origin,
        }));
      if (!active.current) return;
      if (a.workspace_id !== ws.id) {
        setIssue(true);
        return;
      }
      const c = await chat.mutateAsync({ agent_ids: [a.id] });
      if (!active.current) return;
      // Never put this assignment in the general new-chat composer. That
      // draft may already contain other recipients, private text or files.
      if (
        c.workspace_id !== ws.id ||
        c.kind !== "direct" ||
        c.state !== "open" ||
        c.agent_ids.length !== 1 ||
        c.agent_ids[0] !== a.id
      ) {
        setIssue(true);
        return;
      }
      const draft = draftStore(key(c.id));
      const before = draft.get();
      if (
        before.text ||
        before.files.length ||
        before.saved.length ||
        before.tool ||
        before.tab ||
        before.skill ||
        before.replyTo ||
        before.unsaved ||
        before.choice
      ) {
        setIssue(true);
        return;
      }
      draft.set({ ...before, text: p.task.trim() });
      go("/chat/" + c.id);
    } catch {
      // Each action exposes its own error below. A chat retry must not create another agent.
    } finally {
      pending.current = false;
    }
  };
  return (
    <Dialog
      open
      onOpenChange={(open) => {
        if (!open && !pending.current) close();
      }}
      title={t("Review teammate")}
      about={t("The profile will be visible in {workspace}. The first assignment opens as an unsent draft.", {
        workspace,
      })}
      actions={
        <>
          <Button disabled={busy} onClick={close}>
            {made ? t("Close") : t("Cancel")}
          </Button>
          <Button kind="primary" disabled={!ready} busy={busy} onClick={() => void save()}>
            {made ? t("Open draft") : t("Add and open draft")}
          </Button>
        </>
      }
    >
      <div className="flex flex-col gap-4">
        <fieldset disabled={busy || !!made} className="flex min-w-0 flex-col gap-4">
          <div className="flex flex-wrap items-center gap-3">
            <Avatar name={p.name || "?"} color={p.color} size={52} />
            <div className="flex gap-1" role="group" aria-label={t("Colour")}>
              {avatarColours.map(({ name, hex }) => (
                <button
                  key={hex}
                  type="button"
                  aria-label={t(name)}
                  title={t(name)}
                  aria-pressed={p.color === hex}
                  className={cx(
                    "grid size-8 place-items-center rounded-full border-2 p-0.5",
                    p.color === hex ? "border-fg" : "border-transparent",
                  )}
                  onClick={() => set({ ...p, color: hex })}
                >
                  <span
                    className="grid size-full place-items-center rounded-full text-white"
                    style={{ backgroundColor: hex }}
                  >
                    {p.color === hex && <Check size={15} aria-hidden />}
                  </span>
                </button>
              ))}
            </div>
          </div>
          <div className="grid grid-cols-2 gap-3 narrow:grid-cols-1">
            <Field label={t("Name")}>
              <Input value={p.name} maxLength={60} onChange={(e) => set({ ...p, name: e.target.value })} />
            </Field>
            <Field label={t("Job title")}>
              <Input value={p.title} maxLength={100} onChange={(e) => set({ ...p, title: e.target.value })} />
            </Field>
          </div>
          <Field label={t("Standing instructions")}>
            <Textarea
              rows={4}
              maxLength={4000}
              value={p.instructions}
              onChange={(e) => set({ ...p, instructions: e.target.value })}
            />
          </Field>
          <p className="text-sm text-fg2">
            {t(
              "Starts with suggestions only. It can use workspace chats, tasks and memory. No extra tools or skills.",
            )}
          </p>
        </fieldset>
        <Field label={t("First assignment")}>
          <Textarea
            disabled={busy}
            rows={3}
            maxLength={2000}
            value={p.task}
            onChange={(e) => set({ ...p, task: e.target.value })}
          />
        </Field>
        {duplicate && (
          <p role="alert" className="text-sm text-fail">
            {t("This teammate or name is already on the team. Review your agents before continuing.")}
          </p>
        )}
        {!validTeammate(p) && (
          <p role="alert" className="text-sm text-fail">
            {t("Complete every field. Pick a distinct name and leave out commands and mentions.")}
          </p>
        )}
        {made && (issue || chat.error) && (
          <p role="status">
            {t("The agent was added. Your assignment is still here and has not been sent.")}
          </p>
        )}
        {(create.error || chat.error) && <ErrorNote error={create.error ?? chat.error!} />}
      </div>
    </Dialog>
  );
}
