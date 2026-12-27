import { BookOpenCheck, Plus } from "lucide-react";
import { useId, useState, type ReactNode } from "react";
import type { Agent, Memory, MemoryBudget } from "@/contracts";
import { useAction, useHasAll, useOp } from "@/engine";
import { t } from "@/i18n";
import { Button, Checkbox, Dialog, ErrorNote, Field, Input, Load, Textarea, toast } from "@/kit";
import { agentName } from "./names";

const pageSize = 40;

type Props = {
  agent: Agent;
  importer: (blockedBy?: string) => ReactNode;
  review: (notes: Memory[]) => ReactNode;
  children: ReactNode;
};

/** Mounted only for the workspace owner and keyed by agent. */
export function SavedNotes({ agent, importer, review, children }: Props) {
  const enabled = useHasAll([
    "memory.budget",
    "memory.set_budget",
    "memory.add_private",
    "memory.budget_notes",
  ]);
  const [dialog, show] = useState<"limit" | "add">();
  const [reviewing, inspect] = useState(false);
  const [page, changePage] = useState(0);
  const warning = useId();
  const input = { agent_id: agent.id };
  const usage = useOp("memory.budget", input, { enabled });
  const budget = usage.data;
  const count = budget?.retained ?? 0;
  const last = Math.max(0, Math.ceil(count / pageSize) - 1);
  const here = Math.min(last, page);
  const notes = useOp(
    "memory.budget_notes",
    { ...input, offset: here * pageSize },
    { enabled: enabled && reviewing && count > 0 },
  );
  if (enabled && usage.isLoading) return null;
  if (!enabled || !budget)
    return (
      <>
        {usage.error && <ErrorNote error={usage.error} onRetry={() => void usage.refetch()} />}
        <div className="mb-4">{importer()}</div>
        {children}
      </>
    );
  const full = budget.limit != null && count >= budget.limit;
  const done = () => {
    show(undefined);
    void usage.refetch();
  };
  return (
    <>
      <section
        aria-label={t("Saved notes")}
        className="mb-4 flex flex-col gap-3 rounded-xl border border-line bg-surface p-4"
      >
        <div className="flex flex-wrap items-center justify-between gap-2">
          <div className="min-w-0">
            <h2 className="flex items-center gap-2 font-medium wrap-anywhere">
              <BookOpenCheck size={17} aria-hidden className="shrink-0" />
              {budget.limit == null
                ? t("{n} saved · No limit", { n: count })
                : t("{n} saved · Limit {max}", { n: count, max: budget.limit })}
            </h2>
            <p className="mt-1 text-sm text-fg2">
              {t("{own} private · {other} shared", { own: budget.private, other: count - budget.private })}
            </p>
          </div>
          <Button size="sm" onClick={() => show("limit")}>
            {budget.limit == null ? t("Set limit") : t("Edit limit")}
          </Button>
        </div>
        {budget.limit != null && budget.limit > 0 && (
          <div className="h-1.5 overflow-hidden rounded-full bg-hover" aria-hidden>
            <div
              className="h-full rounded-full bg-accent"
              style={{ width: Math.min(100, (count / budget.limit) * 100) + "%" }}
            />
          </div>
        )}
        {full && (
          <p id={warning} role="status" className="rounded-md bg-wait-soft p-2 text-sm">
            {t("New notes are paused. You can still read and correct saved notes.")}
          </p>
        )}
        <div className="flex flex-wrap items-center gap-2">
          <Button
            size="sm"
            icon={Plus}
            disabled={full}
            aria-describedby={full ? warning : undefined}
            onClick={() => show("add")}
          >
            {t("Add private note")}
          </Button>
          {importer(full ? warning : undefined)}
          {count > 0 && (
            <Button
              size="sm"
              kind="ghost"
              onClick={() => {
                changePage(0);
                inspect(!reviewing);
              }}
            >
              {reviewing ? t("Back to private notes") : t("Review counted notes")}
            </Button>
          )}
        </div>
      </section>
      {reviewing && count > 0 ? (
        <>
          <SectionLabel />
          <Load query={notes}>{review}</Load>
          {last > 0 && (
            <div className="mt-4 flex flex-wrap items-center justify-between gap-2">
              <Button size="sm" disabled={here === 0} onClick={() => changePage(here - 1)}>
                {t("Previous notes")}
              </Button>
              <span className="text-sm text-fg2" aria-live="polite">
                {t("{page} of {total}", { page: here + 1, total: last + 1 })}
              </span>
              <Button size="sm" disabled={here >= last} onClick={() => changePage(here + 1)}>
                {t("Next notes")}
              </Button>
            </div>
          )}
        </>
      ) : (
        children
      )}
      {dialog === "limit" && <Limit agent={agent} budget={budget} done={done} />}
      {dialog === "add" && <Add agent={agent} full={full} done={done} />}
    </>
  );
}

function SectionLabel() {
  return (
    <p className="mb-3 text-sm text-fg2">
      {t(
        "These include shared notes, older versions and notes waiting for review. Forgetting a shared note removes it for everyone.",
      )}
    </p>
  );
}

type Editor = { agent: Agent; done: () => void };

function Limit({ agent, budget, done }: Editor & { budget: MemoryBudget }) {
  const [previous] = useState(budget.limit ?? null);
  const [unlimited, toggle] = useState(previous == null);
  const [text, edit] = useState(previous == null ? "" : String(previous));
  const save = useAction("memory.set_budget", {
    quiet: true,
    onSuccess: () => {
      toast(t("Memory limit updated"));
      done();
    },
  });
  const valid = unlimited || (/^\d+$/.test(text) && Number(text) <= 1000000);
  const value = unlimited ? null : Number(text);
  const stale = (budget.limit ?? null) !== previous;
  return (
    <Dialog
      open
      title={t("Memory limit for {name}", { name: agentName(agent) })}
      onOpenChange={(open) => !open && !save.isPending && done()}
      actions={
        <>
          <Button disabled={save.isPending} onClick={done}>
            {t("Cancel")}
          </Button>
          <Button
            kind="primary"
            busy={save.isPending}
            disabled={stale || !valid || value === previous}
            onClick={() => save.mutate({ agent_id: agent.id, previous, limit: value })}
          >
            {t("Save limit")}
          </Button>
        </>
      }
    >
      <div className="flex flex-col gap-4">
        <p className="text-sm text-fg2">
          {t(
            "Count private notes and shared notes saved by this agent, including older versions. Lowering the limit never deletes a note.",
          )}
        </p>
        <Checkbox label={t("No limit on saved notes")} checked={unlimited} onChange={toggle} />
        {!unlimited && (
          <Field label={t("Maximum notes")} hint={t("Enter zero to pause new notes.")}>
            <Input
              type="text"
              inputMode="numeric"
              maxLength={7}
              autoFocus
              value={text}
              onChange={(e) => edit(e.target.value)}
            />
          </Field>
        )}
        {!valid && text && <p role="alert">{t("Enter a whole number from 0 to 1,000,000.")}</p>}
        {valid && value != null && value <= budget.retained && (
          <p className="text-sm rounded-md bg-wait-soft p-2">
            {t("All {n} saved notes will stay. New notes will be paused.", { n: budget.retained })}
          </p>
        )}
        {stale && (
          <p role="alert">{t("The limit changed in another window. Reopen this dialog to review it.")}</p>
        )}
        {save.error && <ErrorNote error={save.error} />}
      </div>
    </Dialog>
  );
}

function Add({ agent, full, done }: Editor & { full: boolean }) {
  const [text, edit] = useState("");
  const save = useAction("memory.add_private", {
    quiet: true,
    onSuccess: () => {
      toast(t("Private note saved"));
      done();
    },
  });
  return (
    <Dialog
      open
      title={t("Add private note")}
      onOpenChange={(open) => !open && !save.isPending && done()}
      actions={
        <>
          <Button onClick={done} disabled={save.isPending}>
            {t("Cancel")}
          </Button>
          <Button
            kind="primary"
            disabled={full || !text.trim()}
            busy={save.isPending}
            onClick={() => save.mutate({ agent_id: agent.id, text: text.trim() })}
          >
            {t("Save private note")}
          </Button>
        </>
      }
    >
      <Field
        label={t("What should {name} remember?", { name: agentName(agent) })}
        hint={t("This agent’s AI can use the note in your chats. Leave out passwords, codes and keys.")}
      >
        <Textarea maxLength={2000} rows={4} autoFocus value={text} onChange={(e) => edit(e.target.value)} />
      </Field>
      {full && <p role="alert">{t("New notes are paused. You can still read and correct saved notes.")}</p>}
      {save.error && <ErrorNote error={save.error} />}
    </Dialog>
  );
}
