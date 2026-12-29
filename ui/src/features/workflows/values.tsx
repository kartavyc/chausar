/**
 * Texts that can hold values from earlier steps. A person sees a small label such as "Total"; the
 * definition keeps `{{ nodes.get_invoice.output.total }}`.
 */
import { ChevronDown, ChevronRight, Plus } from "lucide-react";
import {
  type ReactNode,
  createContext,
  use,
  useEffect,
  useEffectEvent,
  useId,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import type { WorkflowOffer, WorkflowOfferGroup } from "@/contracts";
import { useOp } from "@/engine";
import { t } from "@/i18n";
import { Popover, SearchField, cx } from "@/kit";
import type { Def } from "./model";
import { inputTypeWords } from "./tool-input-words";
import { valueName } from "./words";

type Values = { groups: WorkflowOfferGroup[]; name: (expr: string) => string };
const ValuesContext = createContext<Values>({ groups: [], name: (e) => valueName(e) });
export const useValues = () => use(ValuesContext);

/** What this step can use, with examples from the latest run. */
export function ValuesProvider({
  workflow,
  node,
  run,
  def,
  children,
}: {
  workflow: string;
  node: string;
  run?: string | null;
  def: Def;
  children: ReactNode;
}) {
  const q = useOp(
    "workflows.values",
    { id: workflow, node_id: node, run_id: run ?? undefined },
    { topics: ["workflow_runs", "workflows"], keep: true },
  );
  const value = useMemo<Values>(() => {
    const groups = q.data ?? [];
    const names = new Map<string, string>();
    const walk = (o: WorkflowOffer, whole: string) => {
      names.set(o.path, o.parts?.length && !o.path.includes(".output.") ? whole : o.label);
      o.parts?.forEach((p) => walk(p, whole));
    };
    for (const g of groups) g.values.forEach((v) => walk(v, g.title));
    return {
      groups,
      name: (expr) => names.get(expr.split("|")[0]?.trim() ?? "") ?? valueName(expr, def),
    };
  }, [q.data, def]);
  return <ValuesContext value={value}>{children}</ValuesContext>;
}

const HOLE = /\{\{\s*([\s\S]*?)\s*\}\}/g;
const CHIP =
  "mx-px inline-block max-w-full truncate rounded-sm border border-accent-line bg-accent-soft px-1 align-bottom text-[0.92em] leading-[1.35] text-accent-text select-all";

function draw(el: HTMLElement, text: string, name: (e: string) => string) {
  el.textContent = "";
  let at = 0;
  for (const m of text.matchAll(HOLE)) {
    if (m.index > at) el.append(text.slice(at, m.index));
    el.append(chip(m[1] as string, name));
    at = m.index + m[0].length;
  }
  if (at < text.length) el.append(text.slice(at));
}
function chip(expr: string, name: (e: string) => string) {
  const s = document.createElement("span");
  s.contentEditable = "false";
  s.dataset.value = expr;
  s.className = CHIP;
  s.textContent = name(expr);
  s.title = expr;
  return s;
}
function read(el: HTMLElement): string {
  let out = "";
  const walk = (n: Node) => {
    if (n instanceof HTMLElement && n.dataset.value !== undefined) out += `{{ ${n.dataset.value} }}`;
    else if (n instanceof HTMLBRElement) out += "\n";
    else if (n.nodeType === Node.TEXT_NODE) out += n.textContent;
    else n.childNodes.forEach(walk);
  };
  el.childNodes.forEach(walk);
  // Browsers keep one line break at the end so that the caret has somewhere to stand.
  return out.replace(/ /g, " ").replace(/\n$/, (m) => (el.lastChild instanceof HTMLBRElement ? "" : m));
}

/** A labelled text that can hold values. */
export function ValueField({
  label,
  hint,
  error,
  optional,
  value,
  onChange,
  onDone,
  long,
  mono,
  placeholder,
  bare,
  whole,
  tools,
  className,
}: {
  label: string;
  hint?: ReactNode;
  error?: ReactNode;
  optional?: boolean;
  value: unknown;
  onChange: (v: string) => void;
  /** The field was left. */
  onDone?: (v: string) => void;
  /** Several lines. */
  long?: boolean;
  mono?: boolean;
  placeholder?: string;
  /** The label is only read aloud, for fields in a row that already says what they are. */
  bare?: boolean;
  /** A picked value replaces an input that takes one value. */
  whole?: boolean;
  tools?: ReactNode;
  className?: string;
}) {
  const { name } = useValues();
  const box = useRef<HTMLDivElement>(null);
  const caret = useRef<Range | null>(null);
  const text =
    value === null || value === undefined ? "" : typeof value === "string" ? value : JSON.stringify(value);
  const shown = useRef<string | null>(null);
  const id = useId();
  const note = `${id}-note`;

  useLayoutEffect(() => {
    const el = box.current;
    if (!el) return;
    if (shown.current !== text) {
      draw(el, text, name);
      shown.current = text;
      caret.current = null;
      return;
    }
    el.querySelectorAll<HTMLElement>("[data-value]").forEach((c) => {
      const said = name(c.dataset.value ?? "");
      if (c.textContent !== said) c.textContent = said;
    });
  }, [text, name]);

  const tell = () => {
    const el = box.current;
    if (!el) return;
    const next = read(el);
    const typed = [...el.childNodes].some(
      (n) => n.nodeType === Node.TEXT_NODE && /\{\{[\s\S]*?\}\}/.test(n.textContent ?? ""),
    );
    if (typed) {
      // Someone typed or pasted `{{ }}` by hand.
      draw(el, next, name);
      const r = document.createRange();
      r.selectNodeContents(el);
      r.collapse(false);
      getSelection()?.removeAllRanges();
      getSelection()?.addRange(r);
    }
    shown.current = next;
    if (next !== text) onChange(next);
  };
  const remember = useEffectEvent(() => {
    const s = getSelection();
    if (s?.rangeCount && box.current?.contains(s.anchorNode)) caret.current = s.getRangeAt(0).cloneRange();
  });
  useEffect(() => {
    document.addEventListener("selectionchange", remember);
    return () => document.removeEventListener("selectionchange", remember);
  }, []);

  const insert = (expr: string) => {
    const el = box.current;
    if (!el) return;
    const c = chip(expr, name);
    const r = caret.current && el.contains(caret.current.startContainer) ? caret.current : null;
    if (whole) el.replaceChildren(c);
    else if (r) {
      r.deleteContents();
      r.insertNode(c);
    } else el.append(c);
    const after = document.createRange();
    after.setStartAfter(c);
    after.collapse(true);
    el.focus();
    getSelection()?.removeAllRanges();
    getSelection()?.addRange(after);
    caret.current = after;
    tell();
  };

  return (
    <div className={cx("flex min-w-0 flex-col gap-1.5", className)}>
      {!bare && (
        <div className="flex flex-wrap items-center justify-between gap-1">
          <span id={id} className="min-w-0 font-medium wrap-anywhere">
            {label}
            {optional && <span className="font-normal text-mute"> {t("(optional)")}</span>}
          </span>
          <span className="ml-auto flex items-center">
            <ValuePicker onPick={insert} small={!!tools} />
            {tools}
          </span>
        </div>
      )}
      <div className="relative">
        <div
          ref={box}
          // Plain text only, so a paste never brings someone else's formatting.
          contentEditable="plaintext-only"
          suppressContentEditableWarning
          role="textbox"
          tabIndex={0}
          aria-multiline={long || undefined}
          aria-label={bare ? label : undefined}
          aria-labelledby={bare ? undefined : id}
          aria-invalid={Boolean(error) || undefined}
          aria-describedby={error || hint ? note : undefined}
          data-placeholder={placeholder}
          onInput={tell}
          onBlur={() => onDone?.(shown.current ?? "")}
          onKeyDown={(e) => {
            if (e.key === "Enter" && !long) e.preventDefault();
          }}
          className={cx(
            "w-full rounded-md border border-field/70 bg-surface px-2.5 py-1.5 leading-5 whitespace-pre-wrap wrap-anywhere outline-offset-0 transition-colors hover:border-field focus:border-focus focus-visible:outline-1 aria-invalid:border-fail touch:text-[16px]",
            "empty:before:pointer-events-none empty:before:text-mute empty:before:content-[attr(data-placeholder)]",
            long ? "max-h-72 min-h-20 overflow-y-auto" : "min-h-8",
            mono && "font-mono text-sm",
            bare && "pr-8",
          )}
        />
        {bare && (
          <span className="absolute right-1 top-1">
            <ValuePicker onPick={insert} small />
          </span>
        )}
      </div>
      {(error || hint) && (
        <div id={note} className={cx("text-sm", error ? "text-fail" : "text-mute")}>
          {error || hint}
        </div>
      )}
    </div>
  );
}

/** Chooses a value from an earlier step. */
export function ValuePicker({ onPick, small }: { onPick: (expr: string) => void; small?: boolean }) {
  const { groups } = useValues();
  const [open, setOpen] = useState(false);
  const [text, setText] = useState("");
  const pick = (path: string) => {
    onPick(path);
    setOpen(false);
    setText("");
  };
  return (
    <Popover
      open={open}
      onOpenChange={setOpen}
      align="end"
      label={t("Values from earlier steps")}
      className="w-80 max-w-[calc(100vw-1rem)] p-0!"
      trigger={
        small ? (
          <button
            type="button"
            aria-label={t("Insert a value")}
            title={t("Insert a value")}
            className="grid size-6 place-items-center rounded-sm text-mute hover:bg-hover hover:text-fg touch:size-8"
          >
            <Plus size={14} aria-hidden />
          </button>
        ) : (
          <button
            type="button"
            className="inline-flex items-center gap-1 rounded-sm px-1 text-sm text-mute hover:bg-hover hover:text-fg"
          >
            <Plus size={13} aria-hidden />
            {t("Insert a value")}
          </button>
        )
      }
    >
      <div className="sticky top-0 border-b border-line bg-surface p-2">
        <SearchField value={text} onChange={setText} placeholder={t("Find a value")} autoFocus />
      </div>
      <div className="p-1">
        {groups.map((g) => (
          <Group key={g.node_id ?? g.title} group={g} text={text.trim().toLowerCase()} onPick={pick} />
        ))}
        {!groups.length && (
          <p className="px-2 py-3 text-mute">
            {t("Nothing yet. Connect this step to an earlier one first.")}
          </p>
        )}
      </div>
    </Popover>
  );
}

function Group({
  group,
  text,
  onPick,
}: {
  group: WorkflowOfferGroup;
  text: string;
  onPick: (p: string) => void;
}) {
  const hit = (o: WorkflowOffer): boolean =>
    !text || o.label.toLowerCase().includes(text) || Boolean(o.parts?.some(hit));
  const whole = group.title.toLowerCase().includes(text);
  const values = group.values.filter((v) => whole || hit(v));
  if (!values.length) return null;
  return (
    <section className="mb-1" aria-label={group.title}>
      <h3 className="flex items-baseline justify-between gap-2 px-2 pb-0.5 pt-2 text-sm font-medium text-mute">
        <span className="truncate">{group.title}</span>
        {group.maybe && <span className="shrink-0 font-normal">{t("may not have run")}</span>}
      </h3>
      {values.map((v) =>
        v.parts?.length ? (
          <div key={v.path}>
            {v.parts.map((p) => (
              <Value key={p.path} offer={p} depth={0} text={whole ? "" : text} hit={hit} onPick={onPick} />
            ))}
            <Line offer={v} depth={0} onPick={onPick} />
          </div>
        ) : (
          <Line key={v.path} offer={v} depth={0} onPick={onPick} />
        ),
      )}
    </section>
  );
}
function Value({
  offer,
  depth,
  text,
  hit,
  onPick,
}: {
  offer: WorkflowOffer;
  depth: number;
  text: string;
  hit: (o: WorkflowOffer) => boolean;
  onPick: (p: string) => void;
}) {
  const [open, setOpen] = useState(false);
  if (text && !hit(offer)) return null;
  const parts = offer.parts ?? [];
  const more = parts.length > 0;
  const shown = open || Boolean(text);
  return (
    <>
      <div className="flex items-center">
        <Line offer={offer} depth={depth} onPick={onPick} />
        {more && (
          <button
            type="button"
            aria-expanded={shown}
            aria-label={t("What is inside {name}", { name: offer.label })}
            onClick={() => setOpen(!open)}
            className="grid size-7 shrink-0 place-items-center rounded-sm text-mute hover:bg-hover"
          >
            {shown ? <ChevronDown size={14} aria-hidden /> : <ChevronRight size={14} aria-hidden />}
          </button>
        )}
      </div>
      {more &&
        shown &&
        parts.map((p) => (
          <Value key={p.path} offer={p} depth={depth + 1} text={text} hit={hit} onPick={onPick} />
        ))}
    </>
  );
}
function Line({
  offer,
  depth,
  onPick,
}: {
  offer: WorkflowOffer;
  depth: number;
  onPick: (p: string) => void;
}) {
  return (
    <button
      type="button"
      onClick={() => onPick(offer.path)}
      style={{ paddingLeft: 8 + depth * 14 }}
      className="flex min-h-7 min-w-0 flex-1 items-baseline gap-2 rounded-sm py-1 pr-2 text-left outline-none hover:bg-hover focus-visible:bg-hover touch:min-h-10"
    >
      <span className="shrink-0">{offer.label}</span>
      <span className="min-w-0 truncate text-sm text-mute">{sample(offer)}</span>
    </button>
  );
}
/** What it held the last time, or what kind of value it is. */
function sample(o: WorkflowOffer): string {
  const v = o.sample;
  if (v === null || v === undefined || v === "") return inputTypeWords(o.type);
  if (Array.isArray(v)) return v.length === 1 ? t("1 item") : t("{n} items", { n: v.length });
  return typeof v === "object" ? inputTypeWords(o.type) : String(v).slice(0, 80);
}
