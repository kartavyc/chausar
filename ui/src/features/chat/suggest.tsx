import { type KeyboardEvent, useId, useState, useEffect, useLayoutEffect, useRef } from "react";
import { type Agent, type Skill, useHas, useOp } from "@/engine";
import { t } from "@/i18n";
import { cx, IconButton, useStore } from "@/kit";
import { BookOpen, X } from "lucide-react";
import { useAgentAccess, useMay } from "@/shell/role";
import { hasSkill } from "@/features/agents/skill-access";
import type { DraftStore } from "./drafts";
import { selectedSkill } from "./use-here";
import { Face } from "@/features/agents/use-agents";
import { agentName } from "@/features/agents/names";

import { unfinishedSearch } from "./reserved";
import { useTabChoice } from "./use-tab-choice";
import type { TabRef } from "./tab-reference";
import { useToolChoice } from "./use-tool-choice";
import type { RequestedTool } from "@/contracts";
import { useComposerActions, type ComposerActions, type Shortcut } from "./suggest-actions";
import { useAgentMentions } from "./agent-mentions";
import { completionAt, type AgentMention } from "./composer-tokens";
import { reviewedMention } from "./mention-review";
import { useContextMentions } from "./use-context-mentions";
import type { MentionCandidate } from "./context-mentions";

type Option = Shortcut & {
  agent?: AgentMention;
  skill?: Skill;
  request?: RequestedTool;
  tab?: TabRef;
  context?: MentionCandidate;
};
export function useSuggest(
  text: string,
  setText: (v: string) => void,
  area: React.RefObject<HTMLTextAreaElement | null>,
  team: Agent[],
  sideAllowed: boolean,
  draft: DraftStore,
  target: Agent | undefined,
  disabled: boolean,
  actions: ComposerActions,
) {
  const listId = useId();
  const [composing, setComposing] = useState(false);
  const pin = useStore(draft, (d) => d.skill);
  const agents = useAgentMentions(draft, team, () => area.current?.focus());
  const canChat = useAgentAccess();
  const hasSkills = useHas("skills.list");
  const mayListSkills = useMay("skills.list");
  const mayUseSkill = hasSkills && mayListSkills && !!target && canChat([target.id], "chat");
  const skills = useOp("skills.list", {}, { enabled: mayUseSkill, topics: ["skills", "skill_versions"] });
  const eligible =
    target && target.state === "active" && !target.hidden && mayUseSkill
      ? (skills.data ?? []).filter((s) => s.workspace_id === target.workspace_id && hasSkill(target, s))
      : [];
  const picked =
    pin &&
    eligible.find(
      (s) =>
        s.id === pin.id && s.current?.id === pin.revision && s.name === pin.name && target?.id === pin.agent,
    );
  const checkingSkill = !!pin && mayUseSkill && !skills.error && skills.isPending;
  const unavailable = !!pin && (!picked || disabled || !!skills.error);
  function select(s: Skill, next = text) {
    if (!target || pin || disabled || actions.disabled || composing || skills.error) return;
    draft.set((d) =>
      d.text !== text ||
      d.skill ||
      d.tab ||
      (d.tool && d.tool.agent_id !== target.id) ||
      d.mentions?.some((mention) => mention.id !== target.id)
        ? d
        : { ...d, text: next, skill: selectedSkill(s, target) },
    );
    requestAnimationFrame(() => area.current?.focus());
  }
  const [selection, setSelection] = useState({ start: 0, end: 0 });
  const [highlighted, highlight] = useState<string>();
  const [closed, setClosed] = useState("");
  // Restore the insertion point in the same render. Waiting for an animation frame
  // can move the cursor behind the next keystroke when someone types quickly.
  const pending = useRef<{ draft: DraftStore; text: string; position: number } | null>(null);
  function place(value: string, position: number) {
    pending.current = { draft, text: value, position };
    setSelection({ start: position, end: position });
    highlight(undefined);
    setClosed("");
  }
  useLayoutEffect(() => {
    const item = pending.current;
    if (!item) return;
    pending.current = null;
    if (item.draft !== draft || item.text !== text) return;
    area.current?.focus();
    area.current?.setSelectionRange(item.position, item.position);
  });
  const found =
    !composing && !actions.disabled ? completionAt(text, selection.start, selection.end) : undefined;
  const { mark, typed = "", start = 0 } = found ?? {};
  const dismissed = closed === `${start}${mark}`;
  const shortcuts = useComposerActions(draft, actions, dismissed ? undefined : mark, typed, start, area);
  const references = useContextMentions(
    draft,
    actions.references,
    actions.chat,
    dismissed ? undefined : mark,
    typed,
    () => area.current?.focus(),
  );
  const hasTool = useStore(draft, (d) => !!d.tool);
  const tabs = useTabChoice(
    draft,
    target,
    actions.tabs && actions.direct && !pin && !hasTool && !disabled,
    dismissed ? undefined : mark,
    typed,
    () => area.current?.focus(),
  );
  const tools = useToolChoice(
    draft,
    target,
    actions.direct && !tabs.chosen && !disabled && (!pin || pin.agent === target?.id),
    dismissed ? undefined : mark,
    typed,
    start,
    () => area.current?.focus(),
    actions.connectRecipient,
  );
  const search = unfinishedSearch(text);
  const skillMode = mark === "@" && typed.startsWith("skill:");
  const blocked =
    unavailable || agents.blocked || tools.blocked || tabs.blocked || references.blocked || !!search;
  const waiting = shortcuts.waiting || tools.pending || (tabs.mode && tabs.pending) || references.pending;
  const canChooseSkill =
    !pin &&
    !tabs.chosen &&
    (!tools.chosen || tools.chosen.agent_id === target?.id) &&
    !disabled &&
    !actions.disabled &&
    !composing &&
    !skills.error;
  const options: Option[] = [];
  if (mark === "@" && !skillMode) {
    const boundAgent = pin?.agent ?? tools.chosen?.agent_id ?? tabs.chosen?.agent;
    for (const a of agents.available) {
      if (boundAgent && a.id !== boundAgent) continue;
      const agent = reviewedMention(a);
      if (![a.name, agent.label].some((name) => name.normalize().toLowerCase().includes(typed.normalize())))
        continue;
      options.push({
        key: `agent-${a.id}`,
        insert: "",
        agent,
        title: agent.label,
        sub: a.role,
        lead: <Face agent={a} size={22} />,
      });
    }
  }
  if (canChooseSkill) {
    if (skillMode || (mark === "/" && start === 0)) {
      const term = skillMode ? typed.slice(6) : typed;
      for (const s of eligible) {
        if (s.name.toLowerCase().includes(term))
          options.push({ key: s.id, insert: "", skill: s, title: s.name, sub: s.description });
      }
    } else if (mark === "@" && eligible.length && "skill".startsWith(typed)) {
      options.splice(Math.min(1, options.length), 0, {
        key: "choose-skill",
        title: t("Use a skill"),
        insert: "@skill:",
        lead: <BookOpen size={17} aria-hidden />,
      });
    }
  }
  if (
    !pin &&
    !tools.chosen &&
    !tabs.chosen &&
    sideAllowed &&
    mark === "/" &&
    start === 0 &&
    "btw".startsWith(typed)
  ) {
    if (typed === "btw") options.length = 0;
    else
      options.unshift({
        key: "side-chat",
        insert: "/btw ",
        title: "/btw",
        sub: t("Ask something on the side"),
      });
  }
  if (
    actions.compact &&
    !pin &&
    !tools.chosen &&
    !tabs.chosen &&
    mark === "/" &&
    start === 0 &&
    found?.end === text.length &&
    "compact".startsWith(typed)
  ) {
    options.push({
      key: "compact-history",
      insert: "/compact",
      title: "/compact",
      sub: t("Shorten chat history when this chat is idle. This can use AI credits."),
    });
  }
  // Reserve space for shortcuts without taking Enter away from an existing person or skill.
  if (shortcuts.fileMode || tools.mode || tabs.mode || references.mode) options.length = 0;
  options.splice(Math.min(1, options.length), 0, ...shortcuts.items, ...tools.items, ...tabs.items);
  // Keep the usual first choice but leave room for matches when the roster is long.
  options.splice(Math.min(4, options.length), 0, ...references.options);
  const shown = dismissed || waiting ? [] : options.slice(0, 8);
  const first = shown[0]?.key;
  const active = shown.findIndex((option) => option.key === (highlighted ?? first));
  // If an agent disappears while the list is open, Enter must not pick the row that moved up.
  if (highlighted === undefined && first !== undefined) highlight(first);
  const lost = !!found && !dismissed && !waiting && highlighted !== undefined && active === -1;
  const listNotice =
    lost && !shown.length
      ? t("That choice is no longer available. Press Escape to close the list.")
      : waiting
        ? tabs.mode
          ? t("Checking tabs…")
          : tools.pending
            ? t("Checking tools…")
            : references.pending
              ? t("Checking references…")
              : t("Looking for files…")
        : undefined;
  useEffect(() => {
    if (active >= 0) document.getElementById(`${listId}-${active}`)?.scrollIntoView({ block: "nearest" });
  }, [active, listId, typed]);
  const choose = (o: Option) => {
    if (!found || draft.get().text !== text || composing) return;
    if (o.file && !actions.attach(o.file)) return;
    const next = text.slice(0, start) + o.insert + text.slice(found.end);
    if (o.request && !tools.select(o.request, { from: text, to: next })) return;
    if (!o.dialog) place(next, start + o.insert.length);
    if (o.tab)
      draft.set((d) =>
        d.skill || d.tool || d.tab || d.text !== text ? d : { ...d, tab: o.tab, text: next },
      );
    else if (o.skill) select(o.skill, next);
    else if (o.agent) {
      const agent = o.agent;
      draft.set((d) =>
        d.text !== text || d.mentions?.some((mention) => mention.id === agent.id)
          ? d
          : { ...d, text: next, mentions: [...(d.mentions ?? []), agent] },
      );
    } else if (o.context) references.select(o.context, text, next);
    else if (!o.request) setText(next);
    o.pick?.();
  };
  return {
    dialog: shortcuts.dialog ?? tools.dialog,
    tool: tools.chosen,
    toolChip: tools.chip,
    agents,
    references,
    composing,
    setComposing,
    tabs,
    canChooseTab: tabs.canChoose && !tabs.chosen,
    browseTools: !actions.disabled && !composing ? tools.browse : undefined,
    unfinished: search &&
      !(
        start === search.start &&
        (shortcuts.fileMode ||
          tools.mode ||
          (tabs.mode && !tabs.empty) ||
          ((skillMode || references.mode) && shown.length))
      ) && (
        <div
          role="status"
          className="flex flex-wrap items-center gap-2 border-b border-line py-1 pl-3 pr-1 text-sm"
        >
          <span className="min-w-0 flex-1 text-wait-strong">
            {search.kind === "tab"
              ? tabs.empty || t("Choose a tab or remove the unfinished search.")
              : search.kind === "tool"
                ? t("Choose a tool or remove the unfinished search.")
                : search.kind === "skill"
                  ? t("Choose a skill or remove the unfinished search.")
                  : search.kind === "context"
                    ? t("Choose a reference or remove the unfinished search.")
                    : t("Attach a file or remove the unfinished search.")}
          </span>
          {(search.kind === "tab"
            ? tabs.canChoose && !tabs.mode
            : search.kind === "tool"
              ? tools.canChoose && !tools.chosen
              : search.kind === "skill"
                ? canChooseSkill && eligible.length > 0
                : search.kind === "context"
                  ? references.supported && !references.mode
                  : shortcuts.canSearch) && (
            <button
              type="button"
              className="text-accent-text hover:underline"
              onClick={() => {
                const el = area.current;
                el?.focus();
                el?.setSelectionRange(search.end, search.end);
                setSelection({ start: search.end, end: search.end });
                setClosed("");
                highlight(undefined);
              }}
            >
              {t("Resume search")}
            </button>
          )}
          <IconButton
            icon={X}
            label={t("Remove unfinished search")}
            onClick={() => {
              const next = text.slice(0, search.start) + text.slice(search.end);
              place(next, search.start);
              setText(next);
            }}
          />
        </div>
      ),
    pin,
    blocked,
    browse: shortcuts.browse,
    connect: shortcuts.connect,
    skills: canChooseSkill
      ? eligible.map((s) => ({ label: s.name, hint: s.description, onSelect: () => select(s) }))
      : [],
    chip: pin && (
      <div className="flex items-center gap-2 border-b border-line px-3 py-1 text-sm">
        <BookOpen size={15} aria-hidden className="shrink-0 text-accent-text" />
        <span className="min-w-0 flex-1 break-words" role="status">
          {t("Requested skill")} · <strong>{pin.name}</strong>
          {checkingSkill ? (
            <span className="block text-xs text-mute">{t("Checking this skill…")}</span>
          ) : unavailable ? (
            <span className="block text-xs text-wait-strong">
              {t("This skill changed or is unavailable here. Remove it to continue.")}
            </span>
          ) : (
            target && <span className="text-xs text-mute"> · {agentName(target)}</span>
          )}
        </span>
        <IconButton
          icon={X}
          label={t("Remove requested skill")}
          onClick={() => {
            draft.set((d) => ({ ...d, skill: undefined }));
            area.current?.focus();
          }}
        />
      </div>
    ),
    open: (m: string) => {
      if (actions.disabled || composing) return;
      const el = area.current;
      const pos = el?.selectionStart ?? text.length;
      const end = el?.selectionEnd ?? pos;
      const gap = pos > 0 && !/\s/.test(text[pos - 1] ?? "") ? " " : "";
      const next = text.slice(0, pos) + gap + m + text.slice(end);
      place(next, pos + gap.length + m.length);
      setText(next);
    },
    onSelect: (e: { currentTarget: HTMLTextAreaElement }) => {
      if (
        closed &&
        !/(?:^|\s)[@/][^\s@/]*$/.test(e.currentTarget.value.slice(0, e.currentTarget.selectionStart))
      )
        setClosed("");
      // A browser can report selection again on keyup without a caret move.
      // Keep the keyboard highlight until the user changes the search or moves.
      const { selectionStart: start, selectionEnd: end, value } = e.currentTarget;
      if (start !== selection.start || end !== selection.end || value !== text) highlight(undefined);
      if (start !== selection.start || end !== selection.end) setSelection({ start, end });
    },
    onKeyDown: (e: KeyboardEvent): boolean => {
      if (e.metaKey || e.ctrlKey || e.altKey || e.shiftKey || !found) return false;
      if (waiting && (e.key === "Enter" || e.key === "Escape")) {
        if (e.key === "Escape") setClosed(`${start}${mark}`);
        e.preventDefault();
        e.stopPropagation();
        return true;
      }
      if (!shown.length && !lost) return false;
      const move = e.key === "ArrowDown" ? 1 : e.key === "ArrowUp" ? -1 : 0;
      if (move && shown.length) {
        const index =
          active === -1 ? (move === 1 ? 0 : shown.length - 1) : (active + move + shown.length) % shown.length;
        highlight(shown[index]?.key);
      } else if (e.key === "Enter" || e.key === "Tab") {
        const o = shown[active];
        if (o) choose(o);
        else if (e.key === "Tab") return false;
      } else if (e.key === "Escape") setClosed(`${start}${mark}`);
      else return false;
      e.preventDefault();
      e.stopPropagation();
      return true;
    },
    aria: shown.length
      ? ({
          "aria-autocomplete": "list",
          "aria-controls": listId,
          "aria-activedescendant": active >= 0 ? `${listId}-${active}` : undefined,
        } as const)
      : {},
    list: listNotice ? (
      <div
        role="status"
        className="absolute bottom-full left-0 z-20 mb-1.5 rounded-lg border border-line bg-surface p-2 text-sm text-mute shadow-lift"
      >
        {listNotice}
      </div>
    ) : (
      shown.length > 0 && (
        <div
          id={listId}
          role="listbox"
          aria-label={
            tabs.mode
              ? t("Mention a browser tab")
              : tools.mode
                ? t("Choose a connected tool")
                : shortcuts.fileMode
                  ? t("Attach a workspace file")
                  : references.mode
                    ? t("Mention a reference")
                    : mark === "@"
                      ? t("People and references")
                      : t("Skills and shortcuts")
          }
          className="absolute bottom-full left-0 z-20 mb-1.5 max-h-[min(18rem,42dvh)] w-96 max-w-full overflow-auto rounded-lg border border-line bg-surface p-1 shadow-lift"
        >
          {shown.map((o, i) => (
            <button
              type="button"
              key={o.key}
              id={`${listId}-${i}`}
              role="option"
              tabIndex={-1}
              aria-selected={i === active}
              onPointerMove={(e) => {
                if (e.pointerType === "mouse") highlight(o.key);
              }}
              onPointerDown={(e) => {
                if (e.pointerType === "mouse") e.preventDefault();
              }}
              onClick={() => choose(o)}
              title={o.request?.tool ?? o.sub}
              className={cx(
                "flex w-full text-left cursor-pointer items-center gap-2.5 rounded-sm px-2 py-1.5",
                i === active && "bg-hover",
              )}
            >
              {o.lead}
              <span className="min-w-0">
                <bdi className={cx("block font-medium", o.request ? "wrap-anywhere" : "truncate")}>
                  {o.title}
                </bdi>
                {o.sub && <span className="block text-xs text-mute wrap-anywhere line-clamp-2">{o.sub}</span>}
              </span>
            </button>
          ))}
        </div>
      )
    ),
  };
}
