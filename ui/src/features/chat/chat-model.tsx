import { MoreAction, type ComposerMore } from "./composer-more";
import { ChevronDown, Clock3, Cpu } from "lucide-react";
import { use, useState } from "react";
import { DraftModel } from "./draft-model";
import type { Choice, NextChatAi } from "@/contracts";
import {
  type Agent,
  type Conversation,
  type Provider,
  useAction,
  useHas,
  useOp,
  useOperations,
  usePatch,
} from "@/engine";
import { backupRoute } from "@/features/ai/backups";
import { CheckProgram } from "@/features/ai/check-program";
import { InstalledPrograms, mightFindProgram } from "@/features/ai/installed-programs";
import { ModelPick, effortWords } from "@/features/ai/model-pick";
import { CreditNotice } from "@/features/ai/plan-credits";
import { PlanChoice } from "@/features/ai/plan-choice";
import { agentName } from "@/features/agents/names";
import { t } from "@/i18n";
import { Button, Dialog, ErrorNote, Spinner } from "@/kit";
import { useMay, useOwner } from "@/shell/role";
import { Link } from "@/shell/router";
import { ModelHistory } from "./chat-model-history";
import { WorkChatBackups, usableBackups } from "./work-chat-backups";

// Older engines return reply history for work chats without the work AI settings.

const available = (p: Provider) => p.connected && p.state === "ready" && p.works_here !== false;
const same = (a: Choice | null, b: Choice | null) =>
  (a?.provider_id ?? null) === (b?.provider_id ?? null) &&
  (a?.model ?? null) === (b?.model ?? null) &&
  (a?.effort ?? null) === (b?.effort ?? null);
// A pending reset to agent settings is different from no scheduled change.
const sameNext = (a: NextChatAi | null, b: NextChatAi | null) =>
  Boolean(a) === Boolean(b) && same(a?.choice ?? null, b?.choice ?? null);
const sameBackups = (a: Choice[] | null, b: Choice[] | null) =>
  a === b || (a != null && b != null && a.length === b.length && a.every((pick, i) => same(pick, b[i]!)));

/** The preference for the next reply. Never use this as evidence of which model replied. */
function describe(
  want: Choice,
  usual: Choice | undefined,
  providers: Provider[],
  format: "full" | "compact" | "draft" = "full",
) {
  const id = want.provider_id ?? usual?.provider_id;
  if (!id) return t("Agent settings");
  const p = providers.find((p) => p.id === id);
  const inherits = id === usual?.provider_id ? usual : undefined;
  const model = want.model ?? inherits?.model;
  const effort =
    want.effort ?? (want.model == null || want.model === inherits?.model ? inherits?.effort : undefined);
  const selected = p?.models.find((m) => (model ? m.id === model : m.is_default));
  const name = selected?.name || selected?.id || model;
  // Only fold an inherited catalogue default. Keep every explicit choice,
  // actual account, reported price and availability warning in the draft.
  const draft = format === "draft";
  const inherited = !want.provider_id && !model && !effort && p && available(p);
  const modelName =
    model || (format !== "full" && name)
      ? name
      : name
        ? t("{model} (provider default)", { model: name })
        : t("Provider default");
  return [
    p?.name || id,
    draft && p?.account,
    !(draft && inherited) && modelName,
    effort && t("Thinking · {level}", { level: t(effortWords[effort]) }),
    draft && (p?.kind === "api" ? t("Pay per use") : selected?.hosted?.priced && t("Server lists a price")),
    p && !available(p) && t("Unavailable"),
  ]
    .filter(Boolean)
    .join(" · ");
}

type Props = {
  more?: ComposerMore;
  conversation?: Conversation;
  team: Agent[];
  readOnly?: boolean;
  disabled?: boolean;
  choice?: Choice | null;
  onChoose?: (choice: Choice | null) => void;
};

export function ChatModel({
  more,
  conversation: c,
  team: recipients,
  readOnly,
  disabled,
  choice,
  onChoose,
}: Props) {
  const row = use(DraftModel);
  const team = row?.mentions ?? recipients;
  const owner = useOwner();
  const canList = useMay("providers.list");
  const canDefaults = useMay("providers.choices");
  const operations = useOperations();
  const chooseOp = operations.data?.get("conversations.choose_ai");
  const schema = chooseOp?.input_schema as { properties?: Record<string, unknown> } | undefined;
  const work = c?.kind === "work";
  const workEditor = Boolean(
    work &&
    schema?.properties?.backups &&
    !c.parent_id &&
    !c.routine_run_id &&
    ((c.origin === "task" && c.about?.type === "task") ||
      (c.origin === "agents" && c.about?.type === "teammate")),
  );
  const providers = useOp("providers.list", {}, { enabled: canList, topics: ["providers"] });
  const choices = useOp("providers.choices", {}, { enabled: canDefaults, topics: ["providers"] });
  const canSchedule = useHas("conversations.schedule_ai") && !work;
  const [open, show] = useState(false);
  const [fromMenu, setFromMenu] = useState(false);
  const [editingNext, editNext] = useState(false);
  const [openedBusy, setOpenedBusy] = useState(false);
  const [previousNext, rememberNext] = useState<NextChatAi | null>(null);
  const [previous, remember] = useState<Choice | null>(null);
  const [value, pick] = useState<Choice>({});
  const [previousBackups, rememberBackups] = useState<Choice[] | null>(null);
  const [backups, setBackups] = useState<Choice[] | null>(null);
  const save = useAction("conversations.choose_ai", { quiet: true });
  const schedule = useAction("conversations.schedule_ai", { quiet: true });
  const saving = save.isPending || schedule.isPending;
  const clearError = () => {
    save.reset();
    schedule.reset();
  };
  const patch = usePatch();
  const list = row && !canList ? [] : (providers.data ?? []);
  if (work && (!workEditor || !owner || c.state === "archived"))
    return <ModelHistory key={c.id} chat={c.id} list={list} work />;
  const savedBackups = c?.ai_backups ?? null;
  const usual =
    (row && !canDefaults ? undefined : choices.data?.default) ?? list.find((p) => p.default && p.connected);
  const defaults: Choice | undefined = usual && "id" in usual ? { provider_id: usual.id } : usual;
  const selected = (c ? c.choice : choice) ?? null;
  // The owner's one AI for every agent stands in front of this chat's choice, which is kept.
  const rule = team.find((a) => a.required_ai)?.required_ai ?? null;
  const label = (agent: Agent) => describe(rule ?? selected ?? agent, defaults, list);
  const draftLabel = (agent: Agent) => describe(rule ?? selected ?? agent, defaults, list, "draft");
  const names = Array.from(new Set(team.map(label)));
  const current =
    names.length === 1 ? names[0]! : selected ? describe(selected, defaults, list) : t("Agent settings");
  const busy = Boolean(c && (c.active.length || c.queued));
  const next = c?.next_ai ?? null;
  const nextLabel = next?.choice ? describe(next.choice, defaults, list) : t("Agent settings");
  const locked = busy && !(canSchedule && editingNext);
  const read = readOnly || !owner || !!rule || !chooseOp || (!c && !onChoose) || c?.state === "archived";
  const ready = list.filter(available).map((p) => {
    // For the workspace's chosen provider, its saved model overrides the catalogue default.
    if (p.id !== defaults?.provider_id || !defaults.model) return p;
    return { ...p, models: p.models.map((m) => ({ ...m, is_default: m.id === defaults.model })) };
  });
  const provider = ready.find((p) => p.id === value.provider_id);
  const model = provider?.models.find((m) => (value.model ? m.id === value.model : m.is_default));
  const valid =
    !value.provider_id ||
    Boolean(provider && (!value.model || model) && (!value.effort || model?.efforts?.includes(value.effort)));
  const moved = openedBusy !== busy;
  const stale =
    moved ||
    !same(previous, selected) ||
    !sameNext(previousNext, next) ||
    !sameBackups(previousBackups, savedBackups);
  const chosen = value.provider_id ? value : null;
  const chosenPrimary = chosen?.provider_id ?? team[0]?.provider_id ?? defaults?.provider_id;
  const changed =
    !same(previousNext ? (previousNext.choice ?? null) : previous, chosen) ||
    !sameBackups(previousBackups, backups);
  const cancelNext = busy && next && same(chosen, selected);
  const canSave =
    !read &&
    !locked &&
    !disabled &&
    !stale &&
    changed &&
    (valid || cancelNext) &&
    (backups == null || usableBackups(backups, ready, chosenPrimary)) &&
    !saving;
  const updateNext = (target: NextChatAi | null) => {
    if (!c || !busy || read || !canSchedule || stale || disabled || saving) return;
    schedule.mutate(
      { id: c.id, previous, previous_next: previousNext, next: target },
      {
        onSuccess: (updated) => {
          // The owner may reopen before the event refresh. Keep an already
          // refreshed choice if another window or a drained queue won the race.
          patch("conversations.get", { id: c.id }, (cached) => {
            if (
              cached.updated_at > updated.updated_at ||
              !same(cached.choice ?? null, previous) ||
              !sameNext(cached.next_ai ?? null, previousNext) ||
              !(cached.active.length || cached.queued)
            )
              return cached;
            return { ...cached, next_ai: updated.next_ai, updated_at: updated.updated_at };
          });
          show(false);
        },
      },
    );
  };
  const apply = () => {
    if (!canSave) return;
    if (!c) {
      onChoose?.(chosen);
      show(false);
      return;
    }
    if (busy) {
      updateNext(cancelNext ? null : { choice: chosen });
      return;
    }
    const input = {
      id: c.id,
      choice: chosen,
      previous,
      ...(workEditor && { backups, previous_backups: previousBackups }),
    };
    save.mutate(input, {
      onSuccess: (updated: Conversation) => {
        patch("conversations.get", { id: c.id }, (cached: Conversation) => {
          if (
            cached.updated_at > updated.updated_at ||
            !same(cached.choice ?? null, previous) ||
            !sameBackups(cached.ai_backups ?? null, previousBackups)
          )
            return cached;
          return {
            ...cached,
            choice: updated.choice,
            ai_backups: updated.ai_backups,
            updated_at: updated.updated_at,
          };
        });
        show(false);
      },
    });
  };
  // Keep the default qualifier in the full description and the dialog, while
  // leaving the resolved provider and model in view alongside workspace access.
  const short =
    c && team.length === 1 ? describe(rule ?? selected ?? team[0]!, defaults, list, "compact") : current;
  const title = work
    ? t("AI for this work chat")
    : c?.kind === "side"
      ? t("AI for this side chat")
      : t("AI for this chat");
  // Only attribute the warning to an unambiguous next account. A scheduled
  // switch takes effect after the queue drains, including a reset to the team.
  const preference = rule ?? (next ? next.choice : selected);
  const primary =
    preference?.provider_id ??
    (team.length <= 1 ? (team[0]?.provider_id ?? defaults?.provider_id) : undefined);
  const creditAccount =
    owner && !providers.error && primary === "codex" && ready.find((p) => p.id === primary);
  const planned = next && !rule ? t("After the queue clears · {model}", { model: nextLabel }) : null;
  const review = (menu = false) => {
    setFromMenu(menu);
    remember(selected);
    rememberNext(next);
    rememberBackups(savedBackups);
    setBackups(savedBackups);
    setOpenedBusy(busy);
    editNext(false);
    pick((next ? next.choice : selected) ?? {});
    clearError();
    show(true);
    if (!read && canList && list.some(mightFindProgram)) {
      void providers.refetch({ cancelRefetch: false });
    }
  };
  // Keep exceptions and potentially billable accounts in sight. A menu
  // selection opens the same revision-checked editor as the inline control.
  const account = list.find((p) => p.id === (primary ?? defaults?.provider_id));
  const prominent =
    selected ||
    next ||
    rule ||
    savedBackups ||
    names.length > 1 ||
    team.some((a) => a.provider_id || a.model || a.effort || a.next_ai || a.fallback_ai) ||
    providers.error ||
    choices.error ||
    (account ? !available(account) : !!(primary ?? defaults?.provider_id));
  const metered =
    account &&
    (account.kind === "api" ||
      account.service ||
      account.account ||
      account.models.some(
        (m) => (defaults?.model ? m.id === defaults.model : m.is_default) && m.hosted?.priced,
      ));
  return (
    <>
      {more && (
        <MoreAction
          more={more}
          slot="model"
          icon={Cpu}
          label={title}
          hint={[current, planned].filter(Boolean).join(" · ")}
          disabled={disabled}
          onSelect={() => review(true)}
        />
      )}
      {row?.render({
        summary:
          canList && !providers.error && !choices.error && team.length
            ? [...new Set(team.map(draftLabel))].join(", ")
            : current,
        current,
        title,
        disabled,
        review,
        credit: creditAccount && <CreditNotice p={creditAccount} compact />,
      })}
      {!row && more && !prominent && metered && (
        <span className="min-w-0 px-1 py-1 text-xs wrap-anywhere text-fg2">{short}</span>
      )}
      {!row && (!more || prominent) && (
        <button
          type="button"
          aria-label={[current, planned, title].filter(Boolean).join(" · ")}
          title={[current, planned].filter(Boolean).join(" · ")}
          aria-haspopup="dialog"
          disabled={disabled}
          className="inline-flex min-w-0 max-w-full items-center gap-1.5 rounded-md px-2 py-1 text-sm text-fg2 hover:bg-hover hover:text-fg touch:min-h-10"
          onClick={() => review()}
        >
          <Cpu size={14} className="shrink-0" aria-hidden />
          <span className="truncate">{short}</span>
          {planned && <Clock3 size={14} className="shrink-0 text-fg" aria-hidden />}
          <ChevronDown size={13} className="shrink-0" aria-hidden />
        </button>
      )}
      {!row && creditAccount && <CreditNotice p={creditAccount} compact />}
      {open && (
        <Dialog
          open
          title={title}
          returnTo={(row ? fromMenu : !prominent) ? more?.trigger : undefined}
          onOpenChange={(v) => {
            if (!saving) show(v);
          }}
          actions={
            !read &&
            !locked && (
              <>
                <Button kind="ghost" disabled={saving} onClick={() => show(false)}>
                  {t("Cancel")}
                </Button>
                <Button kind="primary" busy={saving} disabled={!canSave} onClick={apply}>
                  {cancelNext
                    ? t("Cancel scheduled change")
                    : busy
                      ? t("Schedule change")
                      : t("Use for this chat")}
                </Button>
              </>
            )
          }
        >
          <div className="flex flex-col gap-4">
            <section className="rounded-md bg-hover p-3 text-sm">
              <h3 className="mb-1 font-medium">
                {rule
                  ? t("Same AI for every agent")
                  : selected
                    ? t("Chat choice")
                    : t("Following agent settings")}
              </h3>
              {names.length > 1 ? (
                team.map((a) => (
                  <p className="wrap-anywhere" key={a.id}>
                    {agentName(a)} · {label(a)}
                  </p>
                ))
              ) : (
                <p className="wrap-anywhere">{current}</p>
              )}
              {owner &&
                !rule &&
                team.map((a) => {
                  const primary = selected?.provider_id ?? a.provider_id ?? defaults?.provider_id;
                  const order = backupRoute(
                    list,
                    primary,
                    savedBackups ?? [...(a.fallbacks ?? []), ...(choices.data?.fallback ?? [])],
                  );
                  if (!a.wait_for_ai && !order) return null;
                  return (
                    <p key={a.id} className="mt-2 text-fg2 wrap-anywhere">
                      {a.wait_for_ai
                        ? t("{name} will not switch accounts automatically.", { name: agentName(a) })
                        : t("{name} may use these backups · {order}", { name: agentName(a), order })}
                    </p>
                  );
                })}
            </section>
            {rule && (
              <div className="flex flex-col items-start gap-2 text-sm text-fg2">
                <p>{t("The owner chose one AI for every agent in this workspace. Backups are not used.")}</p>
                {selected && (
                  <p>
                    {c
                      ? t(
                          "This chat’s own choice is kept and applies again if the owner removes the shared one.",
                        )
                      : t("Remove this chat’s own choice to send with the shared AI.")}
                  </p>
                )}
                {selected && !c && onChoose && (
                  <Button size="sm" disabled={disabled} onClick={() => onChoose(null)}>
                    {t("Use the shared AI")}
                  </Button>
                )}
                {owner && (
                  <Link className="underline" to="/agents">
                    {t("Change it under Agents")}
                  </Link>
                )}
              </div>
            )}
            {!rule && (
              <p className="text-sm text-fg2">
                {work
                  ? t("These choices apply to future work in this chat. Existing replies keep their history.")
                  : c?.kind === "side"
                    ? t(
                        "Only this side chat changes. The main chat and other side chats keep their AI and queues. The agent keeps its backup settings.",
                      )
                    : t(
                        "This choice applies to every agent in this chat. Each agent keeps its backup settings. Replies show which model answered when available.",
                      )}
              </p>
            )}
            {busy && canSchedule && !rule && (
              <section className="flex flex-col gap-2 rounded-md border border-line p-3 text-sm">
                <h3 className="flex items-start gap-2 font-medium wrap-anywhere">
                  <Clock3 size={16} className="mt-0.5 shrink-0" aria-hidden />
                  {planned ?? t("Change AI after this queue")}
                </h3>
                <p className="text-fg2">
                  {t(
                    "Anything running or queued keeps the current AI, including messages you add before the queue clears. Held messages must finish or be removed first.",
                  )}
                </p>
                {!read && !editingNext && (
                  <div className="flex flex-wrap gap-2">
                    <Button size="sm" disabled={saving || stale || disabled} onClick={() => editNext(true)}>
                      {next ? t("Change next AI") : t("Choose next AI")}
                    </Button>
                    {next && (
                      <Button
                        size="sm"
                        kind="ghost"
                        disabled={saving || stale || disabled}
                        onClick={() => updateNext(null)}
                      >
                        {t("Cancel scheduled change")}
                      </Button>
                    )}
                  </div>
                )}
              </section>
            )}
            {owner && !rule && canList && !providers.error && (
              <PlanChoice
                accounts={ready}
                selected={
                  value.provider_id ??
                  (team.length <= 1 ? (team[0]?.provider_id ?? defaults?.provider_id) : undefined)
                }
                pick={
                  read || locked || stale || disabled || saving
                    ? undefined
                    : (id) => {
                        clearError();
                        pick({ provider_id: id });
                      }
                }
              />
            )}
            {locked && !canSchedule && !rule && (
              <p role="status">
                {t("Wait until this chat has no work running or queued before changing its AI.")}
              </p>
            )}
            {!owner && !rule && <p>{t("Only the owner can change this chat’s AI.")}</p>}
            {!read && !locked && (
              <>
                {providers.isLoading ? (
                  <Spinner label={t("Loading")} />
                ) : providers.error ? (
                  <ErrorNote error={providers.error} onRetry={() => void providers.refetch()} />
                ) : (
                  <>
                    {(ready.length > 0 || selected || next) && (
                      <ModelPick
                        value={valid ? value : {}}
                        usual={t("Agent settings")}
                        list={ready}
                        onChange={(v) => {
                          clearError();
                          pick(v);
                        }}
                      />
                    )}
                    {provider?.account && (
                      <p className="text-sm text-fg2 wrap-anywhere">
                        {t("Currently signed in · {account}", { account: provider.account })}
                      </p>
                    )}
                    {provider?.note && <p className="text-sm text-fg2">{t(provider.note)}</p>}
                    {!valid && (
                      <p role="alert">
                        {t("That AI or model is unavailable. Choose another or return to agent settings.")}
                      </p>
                    )}
                    {(selected || next) && value.provider_id && (
                      <Button
                        size="sm"
                        className="self-start"
                        onClick={() => {
                          pick({});
                          clearError();
                        }}
                      >
                        {t("Return to agent settings")}
                      </Button>
                    )}
                    {!ready.length && (
                      <p className="text-sm">
                        {t("No connected AI is ready for this workspace.")}{" "}
                        <Link className="underline" to="/settings/ai">
                          {t("AI settings")}
                        </Link>
                      </p>
                    )}
                  </>
                )}
              </>
            )}
            {workEditor && !read && !locked && !providers.isLoading && !providers.error && (
              <WorkChatBackups
                list={ready}
                value={backups}
                primary={chosenPrimary}
                disabled={saving || stale || disabled}
                onChange={(value) => {
                  clearError();
                  setBackups(value);
                }}
              />
            )}
            {!read && canList && !providers.error && <InstalledPrograms list={list} />}
            {!read && canList && !providers.error && <CheckProgram list={list} refresh={providers.refetch} />}
            {c && <ModelHistory chat={c.id} list={list} />}
            {!read && stale && (
              <p role="alert">
                {moved
                  ? t("The work in this chat changed. Reopen the picker before saving.")
                  : t("The AI changed in another window. Reopen this picker to review the latest choice.")}
              </p>
            )}
            {save.error && <ErrorNote error={save.error} />}
            {schedule.error && <ErrorNote error={schedule.error} />}
          </div>
        </Dialog>
      )}
    </>
  );
}
