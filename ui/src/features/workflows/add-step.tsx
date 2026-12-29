/** The list of things a workflow can do: kinds of step first, then every tool by search. */
import { Command } from "cmdk";
import { Popover as P } from "radix-ui";
import { useMemo, useState } from "react";
import type { NodeKind, PaletteTool } from "@/contracts";
import { t } from "@/i18n";
import { cx } from "@/kit";
import { useNarrow } from "@/shell/layout";
import { panelLook } from "@/kit/overlay";
import { looseSteps, type Def, type Config, type NewStep } from "./model";
import type { Names } from "./names";
import { toolSummary, toolTitle } from "./brief";
import { mailSteps } from "./mail-output";
import { icons, kindNames, nameOf } from "./words";

const groups: { title: string; kinds: NodeKind[] }[] = [
  { title: "Do something", kinds: ["agent", "tool", "human", "model"] },
  { title: "Decide and repeat", kinds: ["condition", "switch", "each", "wait"] },
  { title: "Work with data", kinds: ["transform", "http", "code", "workflow"] },
  { title: "On screen and media", kinds: ["browser", "computer", "media"] },
  { title: "Begin and end", kinds: ["trigger", "end"] },
];
const about: Record<NodeKind, string> = {
  agent: "Give one of your agents a piece of work",
  tool: "One exact thing, in Chausar or a connected app",
  human: "Ask you or someone else, and wait for the answer",
  model: "Read, write, sort or summarise",
  condition: "Go one way or the other",
  switch: "One of several ways, by a value",
  each: "The same steps for every item in a list",
  wait: "For a time, or until something happens",
  transform: "Pick, rename or combine values",
  http: "Fetch from or send to a web address",
  code: "A little JavaScript",
  workflow: "Use another workflow as one step",
  browser: "Open pages and act on them",
  computer: "Work in an app on this computer",
  media: "Images, video and sound",
  trigger: "Another way to set it off",
  end: "Stop here, with a result",
};
const kindOf = (tool: PaletteTool): NodeKind =>
  tool.area === "browser"
    ? "browser"
    : tool.area === "computer"
      ? "computer"
      : tool.area === "content"
        ? "media"
        : "tool";

/** Tools that fit what was typed, best first. Every word has to appear somewhere. */
export function findTools(tools: PaletteTool[], text: string, most = 30): PaletteTool[] {
  const words = text.toLowerCase().split(/\s+/).filter(Boolean);
  if (!words.length) return [];
  const score = (x: PaletteTool) => {
    const [title, name, more] = [
      toolTitle(x).toLowerCase(),
      x.name.toLowerCase(),
      [x.title, x.about].join(" ").toLowerCase(),
    ];
    let sum = 0;
    for (const w of words) {
      const one = title.startsWith(w)
        ? 6
        : title.includes(` ${w}`)
          ? 5
          : name.includes(w)
            ? 4
            : title.includes(w)
              ? 3
              : more.includes(w)
                ? 1
                : 0;
      if (!one) return 0;
      sum += one;
    }
    return sum;
  };
  return tools
    .map((x) => ({ x, s: score(x) }))
    .filter((r) => r.s > 0)
    .toSorted((a, b) => b.s - a.s || a.x.title.localeCompare(b.x.title))
    .slice(0, most)
    .map((r) => r.x);
}

export const DRAG = "application/x-chausar-step";
// Only an opaque token crosses the native drag boundary. Read the step
// from this editor's own palette, never from a different page or window.
export type PaletteDrag = { token: string; step: NewStep; def: Def };

export function StepList({
  names,
  onPick,
  className,
  drag,
  noStart,
  between,
}: {
  names: Names;
  onPick: (s: NewStep) => void;
  className?: string;
  /** Rows can be dragged onto the canvas. */
  drag?: (step: { token: string; step: NewStep } | null) => void;
  /** An existing line. The step must be able to carry on to the destination. */
  between?: Def;
  /** Where a start makes no sense: in the middle of a path. */
  noStart?: boolean;
}) {
  const [text, setText] = useState("");
  const blank = useMemo(
    () => new Map(names.palette?.kinds.map((k) => [k.kind, k.config as Config])),
    [names.palette],
  );
  const typed = text.trim().toLowerCase();
  const tools = useMemo(() => findTools(names.palette?.tools ?? [], typed), [names.palette, typed]);
  const mail = mailSteps(names, typed);
  const loose = useMemo(
    () =>
      between
        ? looseSteps(between).filter((s) =>
            [nameOf(s), s.id, t(kindNames[s.kind])].join(" ").toLowerCase().includes(typed),
          )
        : [],
    [between, typed],
  );
  const ofKind = (kind: NodeKind): NewStep => ({
    kind,
    title: t(kindNames[kind]),
    config: blank.get(kind) ?? {},
  });
  const ofTool = (x: PaletteTool): NewStep => ({
    kind: kindOf(x),
    title: toolTitle(x),
    config: { tool: x.name, input: {} },
  });
  const row = (key: string, step: NewStep, sub: string) => {
    const Icon = icons[step.kind];
    return (
      <Command.Item
        key={key}
        value={key}
        onSelect={() => onPick(step)}
        draggable={!!drag}
        onDragEnd={drag ? () => drag(null) : undefined}
        onDragStart={
          drag
            ? (e) => {
                const token = crypto.randomUUID();
                e.dataTransfer.setData(DRAG, token);
                drag({ token, step });
                e.dataTransfer.effectAllowed = "copy";
              }
            : undefined
        }
        className="flex items-start gap-2.5 rounded-sm px-2 py-1.5 data-[selected=true]:bg-hover touch:py-2.5"
      >
        <Icon size={16} strokeWidth={1.75} className="mt-0.5 shrink-0 text-mute" aria-hidden />
        <span className="min-w-0">
          <span className="block truncate">{step.title}</span>
          <span className="block truncate text-sm text-mute">{sub}</span>
        </span>
      </Command.Item>
    );
  };
  return (
    <Command
      shouldFilter={false}
      loop
      label={t("Add a step")}
      className={cx("flex min-h-0 min-w-0 flex-col", className)}
    >
      <Command.Input
        autoFocus
        value={text}
        onValueChange={setText}
        placeholder={t("What should happen?")}
        className="h-10 shrink-0 border-b border-line bg-transparent px-3 outline-none touch:text-[16px]"
      />
      <Command.List className="min-h-0 flex-1 overflow-y-auto p-1">
        {loose.length > 0 && (
          <Command.Group
            heading={t("Move an unconnected step here")}
            className="[&_[cmdk-group-heading]]:px-2 [&_[cmdk-group-heading]]:pb-0.5 [&_[cmdk-group-heading]]:pt-2 [&_[cmdk-group-heading]]:text-sm [&_[cmdk-group-heading]]:text-mute"
          >
            {loose.map((s) =>
              row(
                "existing/" + s.id,
                { kind: s.kind, title: nameOf(s), config: s.config ?? {}, existing: s },
                t(kindNames[s.kind]) + " · " + s.id,
              ),
            )}
          </Command.Group>
        )}
        {groups.map((g) => {
          const kinds = g.kinds.filter(
            (k) =>
              !(noStart && k === "trigger") &&
              !(between && k === "end") &&
              `${t(kindNames[k])} ${t(about[k])}`.toLowerCase().includes(typed),
          );
          return kinds.length ? (
            <Command.Group
              key={g.title}
              heading={t(g.title)}
              className="[&_[cmdk-group-heading]]:px-2 [&_[cmdk-group-heading]]:pb-0.5 [&_[cmdk-group-heading]]:pt-2 [&_[cmdk-group-heading]]:text-sm [&_[cmdk-group-heading]]:text-mute"
            >
              {kinds.map((k) => row(k, ofKind(k), t(about[k])))}
            </Command.Group>
          ) : null;
        })}
        {mail.length > 0 && (
          <Command.Group
            heading={t("Email")}
            className="[&_[cmdk-group-heading]]:px-2 [&_[cmdk-group-heading]]:pb-0.5 [&_[cmdk-group-heading]]:pt-2 [&_[cmdk-group-heading]]:text-sm [&_[cmdk-group-heading]]:text-mute"
          >
            {mail.map(({ id, step, about }) => row("email/" + id, step, about))}
          </Command.Group>
        )}
        {tools.length > 0 && (
          <Command.Group
            heading={t("Tools")}
            className="[&_[cmdk-group-heading]]:px-2 [&_[cmdk-group-heading]]:pb-0.5 [&_[cmdk-group-heading]]:pt-2 [&_[cmdk-group-heading]]:text-sm [&_[cmdk-group-heading]]:text-mute"
          >
            {tools.map((x) => row(x.name, ofTool(x), toolSummary(x)))}
          </Command.Group>
        )}
        {typed ? (
          <Command.Empty className="px-2 py-4 text-mute">
            {t("No step or tool by that name. An agent can often do it: add “Ask an agent”.")}
          </Command.Empty>
        ) : (
          <p className="px-2 py-2 text-sm text-mute">
            {t("Type to find any of {n} tools.", { n: names.palette?.tools.length ?? 0 })}
          </p>
        )}
      </Command.List>
    </Command>
  );
}

/** The same list, opened next to the plus that was pressed. */
export function StepPopover({
  anchor,
  between,
  names,
  onPick,
  onClose,
}: {
  anchor: HTMLElement | null;
  between?: Def;
  names: Names;
  onPick: (s: NewStep) => void;
  onClose: () => void;
}) {
  const at = useMemo(() => ({ current: anchor }), [anchor]);
  const narrow = useNarrow();
  if (!anchor) return null;
  return (
    <P.Root open onOpenChange={(o) => !o && onClose()}>
      <P.Anchor virtualRef={at as React.RefObject<HTMLElement>} />
      <P.Portal>
        <P.Content
          side={narrow ? "bottom" : "right"}
          align="start"
          sideOffset={8}
          collisionPadding={8}
          aria-label={t("Add a step")}
          className={cx(
            "anim-pop flex h-[min(26rem,var(--radix-popover-content-available-height))] w-80 max-w-[calc(100vw-1rem)]",
            panelLook,
          )}
        >
          <StepList names={names} onPick={onPick} className="flex-1" noStart between={between} />
        </P.Content>
      </P.Portal>
    </P.Root>
  );
}
