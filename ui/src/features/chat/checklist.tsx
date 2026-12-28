import { ListChecks, Plus } from "lucide-react";
import { useRef, useState } from "react";
import type { Conversation, Task } from "@/contracts";
import { useAction, useCall, useHas, useStatus, useWorkspace } from "@/engine";
import { taskSnapshot } from "@/features/work/review";
import { t } from "@/i18n";
import { Button, Checkbox, ErrorNote, Input, cx } from "@/kit";
import { useCan } from "@/shell/role";

// Checklist is a way of making an ordinary, unassigned task. Once it has a
// richer brief or an assignment, use the task panel's full review instead.
export function checklistItem(task: Task, room: Conversation) {
  return (
    task.workspace_id === room.workspace_id &&
    task.about?.type === "conversation" &&
    task.about.id === room.id &&
    task.origin.startsWith("checklist:") &&
    task.archived_at == null &&
    (task.state === "todo" || task.state === "done") &&
    !task.agent_id &&
    !task.run_id &&
    !task.attempts &&
    !task.parent_id &&
    !task.parent_run_id &&
    !task.responsibility?.person_key &&
    !task.brief &&
    !task.outcome &&
    !task.criteria.length &&
    !task.depends_on.length &&
    !task.result &&
    !task.evidence.length
  );
}

type Props = { room: Conversation; disabled: boolean; open: (id: string) => void };

export function ChecklistEntry({ room, disabled, open, visible }: Props & { visible?: Task[] }) {
  const ws = useWorkspace();
  const can = useCan();
  const online = useStatus().state === "online";
  const [value, write] = useState("");
  const [added, record] = useState<Task>();
  const [uncertain, mark] = useState<string>();
  const [checking, check] = useState(false);
  const [missing, miss] = useState(false);
  const field = useRef<HTMLInputElement>(null);
  const call = useCall();
  const success = (task: Task) => {
    record(task);
    write("");
    mark(undefined);
    create.reset();
    miss(false);
    field.current?.focus();
  };
  const create = useAction("tasks.create", { quiet: true });
  if (!can("tasks.create") || room.state === "archived" || ws.id !== room.workspace_id) return null;
  const busy = checking || create.isPending;
  const shown = added && visible?.some((item) => item.id === added.id);
  const title = value.trim();
  const blocked = disabled || busy || !online;
  const about = { type: "conversation", id: room.id };
  const submit = () => {
    if (!title || blocked || uncertain) return;
    const origin = "checklist:" + crypto.randomUUID();
    create.mutate(
      { title, origin, about },
      {
        onSuccess: success,
        onError: (error) => {
          if (
            ![
              "denied",
              "invalid_input",
              "not_found",
              "not_allowed_now",
              "auth_required",
              "conflict",
            ].includes(error.code)
          )
            mark(origin);
        },
      },
    );
  };
  async function verify() {
    if (blocked || !uncertain) return;
    check(true);
    try {
      // A lost response is not permission to create a second task. A matching
      // title is not a receipt either, even in the original conversation.
      const list = await call("tasks.list", { about, limit: 1000 });
      const matches = list.filter(
        (x) => x.workspace_id === ws.id && x.about?.id === room.id && x.origin === uncertain,
      );
      if (matches.length === 1) success(matches[0]!);
      else miss(true);
    } catch {
      miss(true);
    } finally {
      check(false);
    }
  }

  return (
    <form
      className="mt-3 space-y-2 rounded-xl border border-line bg-wash p-3"
      aria-label={t("Shared checklist")}
      onSubmit={(event) => {
        event.preventDefault();
        submit();
      }}
    >
      <h4 className="flex items-center gap-2 font-medium">
        <ListChecks aria-hidden size={16} />
        {t("Shared checklist")}
        {shown && (
          <span role="status" className="ml-auto text-xs text-accent-text">
            {t("Added to Work")}
          </span>
        )}
      </h4>
      <p className="text-sm text-fg2 wrap-anywhere">
        {t(
          "Everyone with access to Work in {workspace} can see these items. No agent starts when you add one.",
          {
            workspace: ws.name,
          },
        )}
      </p>
      <div className="flex items-center gap-2">
        <Input
          ref={field}
          value={value}
          onChange={(e) => {
            write(e.target.value);
            record(undefined);
            create.reset();
          }}
          maxLength={140}
          autoComplete="off"
          placeholder={t("Add a checklist item")}
          aria-label={t("Add a checklist item")}
          readOnly={busy || !!uncertain}
          disabled={disabled}
        />
        <Button
          icon={Plus}
          aria-label={t("Add to shared checklist")}
          busy={create.isPending}
          type="submit"
          disabled={blocked || !title || !!uncertain}
        >
          {t("Add")}
        </Button>
      </div>
      {uncertain ? (
        <div className="space-y-2">
          <p role="alert" className="text-sm">
            {missing
              ? t("Couldn’t confirm this item. Check the board before adding it again.")
              : t("The reply was lost. Check whether this item was saved before trying again.")}
          </p>
          {can("tasks.list") && (
            <Button type="button" size="sm" disabled={blocked} busy={checking} onClick={verify}>
              {t("Check for saved item")}
            </Button>
          )}
        </div>
      ) : (
        create.error && <ErrorNote error={create.error} />
      )}
      {added && !shown && (
        <div className="flex items-center justify-between gap-2 text-sm text-fg2">
          <span role="status" className="min-w-0 truncate">
            {t("Added to Work")} · {added.title}
          </span>
          {can("tasks.get") && (
            <Button type="button" size="sm" kind="ghost" disabled={disabled} onClick={() => open(added.id)}>
              {t("View task")}
            </Button>
          )}
        </div>
      )}
    </form>
  );
}

export function CheckItem({ task, room, disabled, open }: Props & { task: Task }) {
  const can = useCan();
  const online = useStatus().state === "online";
  const handoff = useHas("tasks.handoff");
  const done = task.state === "done";
  const update = useAction("tasks.update", { quiet: true });
  const readOnly = room.state === "archived" || !can("tasks.update");
  const blocked = disabled || !online || update.isPending;
  return (
    <li className="py-2">
      <div className="flex items-center gap-2">
        <Checkbox
          hideLabel
          checked={done}
          disabled={readOnly || blocked}
          label={
            done ? t("Reopen {name}", { name: task.title }) : t("Mark done · {name}", { name: task.title })
          }
          onChange={(checked) => {
            if (!blocked && !readOnly && checked !== done)
              update.mutate({
                id: task.id,
                expected: taskSnapshot(task),
                event: checked ? "finish" : "reopen",
              });
          }}
        />
        <button
          className={cx(
            "min-w-0 flex-1 py-1.5 text-left wrap-anywhere enabled:hover:underline",
            done && "text-mute line-through",
          )}
          type="button"
          onClick={() => open(task.id)}
          disabled={blocked || !can("tasks.get")}
        >
          {task.title}
        </button>
        {!done && room.state === "open" && handoff && can("tasks.handoff") && can("tasks.get") && (
          <Button
            size="sm"
            disabled={blocked}
            aria-label={t("Review handoff · {name}", { name: task.title })}
            onClick={() => open(task.id)}
          >
            {t("Hand off")}
          </Button>
        )}
      </div>
      {update.error && <ErrorNote error={update.error} />}
    </li>
  );
}
