import { Search, UserCheck, Users } from "lucide-react";
import { useLayoutEffect, useRef, useState } from "react";
import type { ActiveRun, Conversation } from "@/contracts";
import { useAction, useHas, useOperations, useOp } from "@/engine";
import { agentName, cleanText } from "@/features/agents/names";
import { useAgents } from "@/features/agents/use-agents";
import { useChannelMembers } from "@/features/channel-roster/members";
import { ChannelRoster, rosterLimit } from "@/features/channel-roster/roster";
import { ScratchpadButton } from "@/features/work/scratchpad";
import { useTaskSearch } from "@/features/work/task-search";
import { ChecklistEntry, CheckItem, checklistItem } from "./checklist";
import { NewTask } from "@/features/work/new-task";
import { taskWords } from "@/features/work/words";
import { t } from "@/i18n";
import {
  Button,
  Dialog,
  ErrorNote,
  Field,
  IconButton,
  Input,
  List,
  Load,
  Row,
  StateLabel,
  useNow,
} from "@/kit";
import { useAsleep } from "@/shell/asleep";
import { openPanel } from "@/shell/panel";
import { useAgentAccess, useCan, useConversationAccess, useOwner } from "@/shell/role";
import { go } from "@/shell/router";
import { ChannelPictureField, ChannelPurposeField, useChannelPicture } from "./channel-metadata-fields";
import { ChatToolButton } from "./tool-button";
import { providerStatus } from "./provider-status";
import { matchingRun, progress, progressLabel, waitLabel } from "./progress";

/** The first agent answers unless the message names a teammate. Each linked task has its own owner. */
export function TeamButton({ conversation: c }: { conversation?: Conversation }) {
  const [show, setShow] = useState<"team" | "task" | null>(null);
  const can = useCan();
  const access = useAgentAccess();
  const { team } = useAgents();
  if (!c && (!can("conversations.create") || !team.some((a) => access([a.id], "chat")))) return null;
  if (c?.kind === "work" || c?.kind === "side") return null;
  const close = () => setShow(null);
  return (
    <>
      {c ? (
        <ChatToolButton
          icon={c.selected_member ? UserCheck : Users}
          label={t("Team and tasks")}
          aria-description={c.selected_member ? t("The owner selected you for this chat.") : undefined}
          onClick={() => setShow("team")}
        />
      ) : (
        <Button size="sm" icon={Users} onClick={() => setShow("team")}>
          {t("New team chat")}
        </Button>
      )}
      {show === "team" && <Team key={c?.id} c={c} close={close} newTask={() => setShow("task")} />}
      {show === "task" && c && <NewTask conversation={c} onClose={close} />}
    </>
  );
}

function Team({ c, close, newTask }: { c?: Conversation; close: () => void; newTask: () => void }) {
  const can = useCan();
  const access = useAgentAccess();
  const chatAccess = useConversationAccess(c);
  const owner = useOwner();
  const schema = useOperations().data?.get("conversations.create")?.input_schema;
  const properties = schema && typeof schema === "object" && "properties" in schema && schema.properties;
  const canSetDetails =
    owner === true &&
    !!properties &&
    typeof properties === "object" &&
    "purpose" in properties &&
    "picture" in properties;
  const { team, lead, byId, query } = useAgents();
  const [name, setName] = useState("");
  const [purpose, setPurpose] = useState("");
  const picture = useChannelPicture();
  const choices = team.filter((a) => access([a.id], "chat"));
  const [original] = useState(c?.agent_ids ?? (lead && choices.includes(lead) ? [lead.id] : []));
  const [ids, setIds] = useState(original);
  const [reviewing, reviewRemoval] = useState(false);
  const saveButton = useRef<HTMLButtonElement>(null);
  const starting = useAction("conversations.create", { quiet: true });
  const saving = useAction("conversations.update", { quiet: true });
  const members = useChannelMembers(
    c,
    ids,
    owner === true &&
      (!!c ||
        (!!properties &&
          typeof properties === "object" &&
          "members" in properties &&
          can("conversations.create") &&
          ids.every((id) => byId.get(id)?.state === "active"))),
    starting.error?.code === "conflict",
    starting.reset,
  );
  const busy = starting.isPending || saving.isPending;
  const group = c?.kind === "group";
  const changed = ids.join() !== original.join();
  const editable = c
    ? !c.channel_id && can("conversations.update") && chatAccess("chat") && c.state !== "archived"
    : can("conversations.create");
  const stale =
    editable && !!c && (saving.error?.code === "conflict" || original.join() !== c.agent_ids.join());
  const waiting = editable && Boolean(c && c.queued > 0);
  const editing = editable && !stale;
  const displayedIds = editing ? ids : (c?.agent_ids ?? []);
  const disabled = !editing || busy || waiting;
  const active = c?.active.map((run) => run.agent_id) ?? [];
  const detailsReady = !picture.busy && !picture.error && (canSetDetails || (!purpose && !picture.pixels));
  // Discussions can have active work that the main chat does not list.
  const removed = group ? original.filter((id) => !ids.includes(id)) : [];
  const valid =
    !disabled &&
    ids.length > 0 &&
    ids.length <= rosterLimit &&
    access(ids, "chat") &&
    (group || active.every((id) => ids.includes(id))) &&
    (c ? changed : name.trim().length > 0 && detailsReady && members.ready);
  const submit = () => {
    if (!valid) return;
    if (c) saving.mutate({ id: c.id, agent_ids: ids, expected_agents: original }, { onSuccess: close });
    else
      starting.mutate(
        {
          title: name.trim(),
          kind: "group",
          agent_ids: ids,
          ...(members.selection && { members: members.selection }),
          ...(purpose && { purpose }),
          ...(picture.pixels && { picture: picture.pixels }),
        },
        {
          onSuccess: (created) => {
            close();
            go("/chat/" + created.id);
          },
        },
      );
  };
  const error = starting.error ?? saving.error;
  const notice = stale ? (
    <p role="alert">{t("The team changed elsewhere. Reopen to see the latest team.")}</p>
  ) : waiting ? (
    <p role="status">{t("Clear or deliver queued messages before changing who receives them.")}</p>
  ) : null;
  // A review is the next step in this dialog. Keep one Escape handler and
  // focus trap throughout, even when the team changes during the review.
  const review = reviewing && editable;
  const keepEditing = useRef<HTMLButtonElement>(null);
  const cancel = useRef<HTMLButtonElement>(null);
  const wasReviewing = useRef(false);
  useLayoutEffect(() => {
    if (review) keepEditing.current?.focus();
    else if (wasReviewing.current)
      (saveButton.current && !saveButton.current.disabled ? saveButton : cancel).current?.focus();
    wasReviewing.current = review;
  }, [review]);
  const back = () => {
    if (busy) return;
    if (review) reviewRemoval(false);
    else close();
  };
  return (
    <Dialog
      open
      onOpenChange={(o) => !o && back()}
      title={review ? t("Remove agents from this chat?") : c ? t("Team and tasks") : t("New team chat")}
      about={
        review
          ? !c?.parent_id
            ? t(
                "This changes the team in the main chat and its discussions. It stops current replies and assigned work for the agents you remove.",
              )
            : t("This stops current replies and assigned work for the agents you remove.")
          : undefined
      }
      actions={
        review ? (
          <>
            <Button ref={keepEditing} disabled={busy} onClick={back}>
              {t("Keep editing")}
            </Button>
            <Button kind="danger" busy={busy} disabled={!valid} onClick={submit}>
              {t("Remove and save")}
            </Button>
          </>
        ) : (
          <>
            <Button ref={cancel} disabled={busy} onClick={back}>
              {c && !changed ? t("Done") : t("Cancel")}
            </Button>
            {editable && (
              <Button
                ref={saveButton}
                kind="primary"
                busy={busy}
                disabled={!valid}
                onClick={() => (removed.length ? reviewRemoval(true) : submit())}
              >
                {c ? t("Save team") : t("Create team chat")}
              </Button>
            )}
          </>
        )
      }
    >
      {review && (
        <>
          <ul className="list-disc space-y-1 pl-5 wrap-anywhere">
            {removed.map((id) => (
              <li key={id}>{agentName(byId.get(id))}</li>
            ))}
          </ul>
          {notice}
          {!stale && error && <ErrorNote error={error} />}
        </>
      )}
      <div className="space-y-5" hidden={review}>
        {!c && (
          <Field label={t("Chat name")}>
            <Input
              value={name}
              onChange={(e) => setName(e.target.value)}
              maxLength={120}
              disabled={busy}
              autoFocus
            />
          </Field>
        )}
        {!c && canSetDetails && (
          <>
            <ChannelPurposeField value={purpose} change={setPurpose} optional disabled={busy} />
            <ChannelPictureField picture={picture} optional disabled={busy} />
          </>
        )}
        <div className="space-y-2">
          {displayedIds.length > 1 && (
            <p className="text-sm text-fg2">
              {t("The first agent answers by default. Use @name for one agent or @everyone for the group.")}
            </p>
          )}
          {c?.channel_id && (
            <Button
              size="sm"
              onClick={() => {
                close();
                go("/chat/" + c.channel_id);
              }}
            >
              {t("View team in main chat")}
            </Button>
          )}
          {editable && !!c && (
            <p className="text-sm text-fg2">{t("Agents you add can read earlier messages.")}</p>
          )}
          {editing && group && !c.parent_id && (
            <p className="text-sm text-fg2">{t("Team changes apply to all discussions.")}</p>
          )}
          {notice}
          {query.error && <ErrorNote error={query.error} onRetry={() => void query.refetch()} />}
          <ChannelRoster
            ids={displayedIds}
            original={editing ? original : displayedIds}
            choices={editing ? choices : []}
            byId={byId}
            editable={editing}
            disabled={disabled}
            working={group ? [] : active}
            onChange={setIds}
          />
          {c?.selected_member && (
            <p className="text-sm text-fg2">{t("The owner selected you for this chat.")}</p>
          )}
          {members.controls(busy)}
          {error && !(reviewing && editable) && members.ready && <ErrorNote error={error} />}
        </div>
        {c && c.active.length > 0 && (
          <section aria-label={t("Current work")} className="space-y-2">
            <h3 className="font-medium">{t("Current work")}</h3>
            {c.active.map((run) => (
              <Current key={run.id} run={run} c={c} close={close} />
            ))}
          </section>
        )}
        {c && !busy && !changed && <ScratchpadButton scope="shared" />}
        {c && can("tasks.board") && (
          <ChatTasks key={c.id} c={c} disabled={busy || changed || stale} close={close} newTask={newTask} />
        )}
      </div>
    </Dialog>
  );
}

function Current({ run, c, close }: { run: ActiveRun; c: Conversation; close: () => void }) {
  const { byId } = useAgents();
  const can = useCan();
  const stop = useAction("runs.stop");
  const access = useConversationAccess(c);
  const now = useNow();
  const mayStop = useHas("runs.stop") && can("runs.stop") && access("chat");
  const inspect = useHas("runs.get") && can("runs.get");
  const detail = useOp(
    "runs.get",
    { id: run.id },
    { enabled: inspect && run.state === "waiting", topics: ["run_waits", "runs"] },
  );
  const record = inspect && !detail.error ? matchingRun(c, run, detail.data) : undefined;
  const waits =
    record?.state === "waiting" && run.state === "waiting"
      ? record.waiting.filter((w) => run.waiting_for.includes(w.title))
      : [];
  const wait = waits.find((w) => w.kind === "provider");
  const reasons = waits
    .filter((w) => w.kind !== "provider")
    .map((w) => (w.kind === "task" ? cleanText(w.title) : waitLabel(w.kind)));
  const state = progress({ ...c, active: [run] }, useAsleep(), byId).state;
  const name = agentName(byId.get(run.agent_id));
  return (
    <div className="flex flex-wrap items-center gap-2">
      <div className="min-w-0 flex-1 basis-32 wrap-anywhere">
        {name} · {progressLabel(state)}
        {reasons.length > 0 && <p className="text-sm text-fg2">{reasons.join(" · ")}</p>}
        {wait && record && (
          <p className="text-sm text-fg2">
            {providerStatus(record, wait, byId.get(run.agent_id)?.waiting, now).text}
          </p>
        )}
      </div>
      {inspect && (
        <Button
          size="sm"
          onClick={() => {
            close();
            openPanel("run", run.id);
          }}
        >
          {t("View progress")}
        </Button>
      )}
      {mayStop && (
        <Button
          size="sm"
          busy={stop.isPending}
          aria-label={t("Stop {name}", { name })}
          onClick={() => stop.mutate({ id: run.id })}
        >
          {t("Stop")}
        </Button>
      )}
    </div>
  );
}

function ChatTasks({
  c,
  disabled,
  close,
  newTask,
}: {
  c: Conversation;
  disabled: boolean;
  close: () => void;
  newTask: () => void;
}) {
  const { tasks, controls, pager, filtered, archived } = useTaskSearch(undefined, c.id);
  const [search, showSearch] = useState(false);
  const expanded = search || filtered;
  const { byId } = useAgents();
  const can = useCan();
  const open = (id: string) => {
    if (!can("tasks.get") || disabled) return;
    close();
    openPanel("task", id);
  };
  return (
    <section aria-label={t("Tasks for this chat")}>
      <header className="flex items-center justify-between gap-2">
        <h3 className="mr-auto font-medium">{t("Tasks for this chat")}</h3>
        <IconButton
          icon={Search}
          label={t("Search and filter tasks")}
          size="sm"
          aria-expanded={expanded}
          disabled={filtered}
          onClick={() => showSearch(!search)}
        />
        {can("tasks.create") && c.state !== "archived" && (
          <Button size="sm" disabled={disabled} onClick={newTask}>
            {t("New task")}
          </Button>
        )}
      </header>
      {tasks.data?.tasks.some(
        (task) => !archived && !!task.agent_id && !["done", "cancelled", "failed"].includes(task.state),
      ) && (
        <p className="mt-2 text-sm text-fg2">
          {t("These tasks run separately. Pausing or archiving the chat leaves them running.")}
        </p>
      )}
      <ChecklistEntry room={c} disabled={disabled} open={open} visible={tasks.data?.tasks} />
      {expanded && controls}
      {pager}
      <Load query={tasks}>
        {({ tasks: rows }) =>
          rows.length === 0 ? (
            <p className="mt-3 text-sm text-mute">
              {archived
                ? t("No matching archived tasks")
                : filtered
                  ? t("No matching tasks")
                  : t("No tasks yet")}
            </p>
          ) : (
            <>
              {c.state !== "archived" &&
                can("tasks.update") &&
                rows.some((x) => x.state === "todo" && checklistItem(x, c)) && (
                  <p className="mt-3 mb-1 text-xs text-fg2">
                    {t("Checking an item marks it done and may start tasks that depend on it.")}
                  </p>
                )}
              <List>
                {rows.map((task) =>
                  checklistItem(task, c) ? (
                    <CheckItem key={task.id} task={task} room={c} disabled={disabled} open={open} />
                  ) : (
                    <Row
                      key={task.id}
                      title={task.title}
                      sub={task.agent_id ? agentName(byId.get(task.agent_id)) : t("Nobody yet")}
                      meta={<StateLabel state={task.state} words={taskWords} />}
                      onOpen={can("tasks.get") && !disabled ? () => open(task.id) : undefined}
                    />
                  ),
                )}
              </List>
            </>
          )
        }
      </Load>
    </section>
  );
}
