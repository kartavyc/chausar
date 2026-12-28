import { Check, ChevronDown, Search, X } from "lucide-react";
import { Checkbox as Cb, RadioGroup as R, Select as S, Switch as Sw } from "radix-ui";
import {
  type ComponentProps,
  type KeyboardEvent as ReactKeyboardEvent,
  type ReactNode,
  createContext,
  use,
  useId,
  useLayoutEffect,
  useRef,
  useState,
} from "react";
import type { Money } from "@/contracts";
import { t } from "@/i18n";
import { said } from "@/i18n/said";
import { cx } from "./cx";
import { minorDigits } from "./format";
import { panelLook } from "./overlay";

const FieldContext = createContext<{ id: string; describedBy?: string; invalid: boolean } | null>(null);
const useField = () => use(FieldContext);

const box =
  "w-full rounded-md border border-field/70 bg-surface text-fg outline-offset-0 transition-colors hover:border-field focus:border-focus focus-visible:outline-1 disabled:opacity-50 aria-invalid:border-fail";

/** A labelled control. The label is always visible; the hint only when the label is not enough. */
export function Field({
  label,
  hint,
  error,
  optional,
  children,
  className,
}: {
  label: string;
  hint?: ReactNode;
  error?: ReactNode;
  optional?: boolean;
  children: ReactNode;
  className?: string;
}) {
  const id = useId();
  const note = `${id}-note`;
  return (
    <div className={cx("flex flex-col gap-1.5", className)}>
      <label htmlFor={id} className="font-medium">
        {label}
        {optional && <span className="font-normal text-mute"> {t("(optional)")}</span>}
      </label>
      <FieldContext value={{ id, describedBy: error || hint ? note : undefined, invalid: Boolean(error) }}>
        {children}
      </FieldContext>
      {(error || hint) && (
        <p id={note} className={cx("text-sm", error ? "text-fail" : "text-mute")}>
          {(typeof error === "string" ? said(error) : error) || hint}
        </p>
      )}
    </div>
  );
}

export function Input({ className, ...rest }: ComponentProps<"input">) {
  const f = useField();
  return (
    <input
      id={f?.id}
      aria-describedby={f?.describedBy}
      aria-invalid={f?.invalid || undefined}
      className={cx(box, "h-8 px-2.5 touch:h-11 touch:text-[16px]", className)}
      {...rest}
    />
  );
}

/** Grows with its content up to `maxRows`. */
export function Textarea({
  className,
  maxRows = 14,
  ref,
  value,
  ...rest
}: ComponentProps<"textarea"> & { maxRows?: number }) {
  const f = useField();
  const own = useRef<HTMLTextAreaElement | null>(null);
  useLayoutEffect(() => {
    const el = own.current;
    if (!el) return;
    el.style.height = "auto";
    const line = parseFloat(getComputedStyle(el).lineHeight);
    el.style.height = `${Math.min(el.scrollHeight + 2, line * maxRows + 18)}px`;
  }, [value, maxRows]);
  return (
    <textarea
      ref={(el) => {
        own.current = el;
        if (typeof ref === "function") ref(el);
        else if (ref) ref.current = el;
      }}
      id={f?.id}
      rows={3}
      value={value}
      aria-describedby={f?.describedBy}
      aria-invalid={f?.invalid || undefined}
      className={cx(box, "resize-none px-2.5 py-1.5 touch:text-[16px]", className)}
      {...rest}
    />
  );
}

export function SearchField({
  value,
  onChange,
  placeholder = t("Search"),
  className,
  ...rest
}: Omit<ComponentProps<"input">, "onChange" | "value"> & { value: string; onChange: (v: string) => void }) {
  return (
    <div className={cx("relative min-w-0", className)}>
      <Search
        size={15}
        className="pointer-events-none absolute left-2.5 top-1/2 -translate-y-1/2 text-mute"
        aria-hidden
      />
      <input
        type="search"
        aria-label={placeholder}
        placeholder={placeholder}
        value={value}
        onChange={(e) => onChange(e.target.value)}
        onKeyDown={(e) => {
          if (e.key === "Escape" && value) {
            e.stopPropagation();
            onChange("");
          }
        }}
        className={cx(
          box,
          "h-8 border-line-strong pl-8 pr-7 [&::-webkit-search-cancel-button]:hidden touch:h-10 touch:text-[16px]",
        )}
        {...rest}
      />
      {value && (
        <button
          type="button"
          aria-label={t("Clear")}
          className="absolute right-1 top-1/2 grid size-6 -translate-y-1/2 place-items-center rounded-sm text-mute hover:bg-hover"
          onClick={() => onChange("")}
        >
          <X size={14} aria-hidden />
        </button>
      )}
    </div>
  );
}

export type Choice<V extends string = string> = {
  value: V;
  label: string;
  hint?: string;
  icon?: ReactNode;
  disabled?: boolean;
};
export function Select<V extends string>({
  value,
  onChange,
  options,
  placeholder = t("Choose"),
  label,
  className,
  quiet,
  disabled,
}: {
  value: V | undefined | null;
  onChange: (v: V) => void;
  options: Choice<V>[];
  placeholder?: string;
  /** Needed when it is not inside a `Field`. */
  label?: string;
  className?: string;
  /** No border, for toolbars and the composer. */
  quiet?: boolean;
  disabled?: boolean;
}) {
  const f = useField();
  return (
    <S.Root value={value ?? ""} onValueChange={(v) => onChange(v as V)} disabled={disabled}>
      <S.Trigger
        id={f?.id}
        aria-label={label}
        aria-describedby={f?.describedBy}
        className={cx(
          quiet
            ? "h-7 rounded-md px-2 text-sm text-fg2 hover:bg-hover touch:h-9"
            : cx(box, "h-8 px-2.5 touch:h-11"),
          "inline-flex min-w-0 items-center justify-between gap-1.5 text-left data-placeholder:text-mute",
          className,
        )}
      >
        <span className="truncate">
          <S.Value placeholder={placeholder} />
        </span>
        <S.Icon asChild>
          <ChevronDown size={14} className="shrink-0 text-mute" aria-hidden />
        </S.Icon>
      </S.Trigger>
      <S.Portal>
        <S.Content
          position="popper"
          sideOffset={4}
          collisionPadding={8}
          className={cx(
            "anim-pop",
            panelLook,
            "max-h-(--radix-select-content-available-height) min-w-(--radix-select-trigger-width) max-w-80 overflow-hidden",
          )}
        >
          <S.Viewport className="p-1">
            {options.map((o) => (
              <S.Item
                key={o.value}
                value={o.value}
                disabled={o.disabled}
                className="relative flex select-none items-start gap-2 rounded-sm py-1.5 pl-2 pr-8 outline-none data-highlighted:bg-hover data-disabled:opacity-45 touch:py-2.5"
              >
                {o.icon}
                <span className="min-w-0">
                  <S.ItemText>{o.label}</S.ItemText>
                  {o.hint && <span className="block text-sm text-mute">{o.hint}</span>}
                </span>
                <S.ItemIndicator className="absolute right-2 top-2 text-accent-text">
                  <Check size={15} aria-hidden />
                </S.ItemIndicator>
              </S.Item>
            ))}
          </S.Viewport>
        </S.Content>
      </S.Portal>
    </S.Root>
  );
}

/** On or off, taking effect at once. Put the words in `label`; they are part of the target. */
export function Switch({
  checked,
  onChange,
  label,
  hint,
  disabled,
}: {
  checked: boolean;
  onChange: (v: boolean) => void;
  label: string;
  hint?: ReactNode;
  disabled?: boolean;
}) {
  const id = useId();
  return (
    <div className="flex items-start justify-between gap-6">
      <label htmlFor={id} className="min-w-0 flex-1 py-0.5">
        <span className="block font-medium">{label}</span>
        {hint && <span className="block text-sm text-mute">{hint}</span>}
      </label>
      <Sw.Root
        id={id}
        checked={checked}
        onCheckedChange={onChange}
        disabled={disabled}
        className="relative mt-0.5 h-5 w-9 shrink-0 rounded-sm border border-field bg-surface transition-colors after:absolute after:-inset-2 data-[state=checked]:border-accent data-[state=checked]:bg-accent disabled:opacity-50"
      >
        <Sw.Thumb className="block size-3.5 translate-x-0.5 rounded-xs bg-field transition-transform data-[state=checked]:translate-x-4.5 data-[state=checked]:bg-on-peacock" />
      </Sw.Root>
    </div>
  );
}

export function Checkbox({
  checked,
  onChange,
  label,
  hideLabel,
  disabled,
}: {
  checked: boolean | "indeterminate";
  onChange: (v: boolean) => void;
  label: string;
  hideLabel?: boolean;
  disabled?: boolean;
}) {
  const id = useId();
  return (
    <span className="inline-flex items-center gap-2">
      <Cb.Root
        id={id}
        aria-label={hideLabel ? label : undefined}
        checked={checked}
        onCheckedChange={(v) => onChange(v === true)}
        disabled={disabled}
        className="relative grid size-4 shrink-0 place-items-center rounded-xs border border-field bg-surface text-accent-ink after:absolute after:-inset-2 data-[state=checked]:border-accent data-[state=checked]:bg-accent data-[state=indeterminate]:border-accent data-[state=indeterminate]:bg-accent disabled:opacity-50"
      >
        <Cb.Indicator>
          {checked === "indeterminate" ? (
            <span className="block h-0.5 w-2 bg-current" />
          ) : (
            <Check size={12} strokeWidth={3} aria-hidden />
          )}
        </Cb.Indicator>
      </Cb.Root>
      {!hideLabel && <label htmlFor={id}>{label}</label>}
    </span>
  );
}

/**
 * Radix checks a choice when an arrow key moves focus to it, but in a window its first press only
 * moved the focus (the choice followed only while the key was held). Here the move itself chooses.
 */
function useArrowChoice<V extends string>(value: V | null | undefined, onChange: (v: V) => void) {
  // Radix defers the focus move. A previous keyup (including Shift+Tab)
  // must not clear a newer arrow before its focus event arrives.
  const arrow = useRef<ReactKeyboardEvent | null>(null);
  return {
    root: {
      onKeyDown: (e: ReactKeyboardEvent) => {
        arrow.current = e.key.startsWith("Arrow") ? e : null;
      },
      onKeyUp: () => {
        const pending = arrow.current;
        if (pending) {
          setTimeout(() => {
            if (arrow.current === pending) arrow.current = null;
          });
        }
      },
    },
    item: (v: V) => ({
      onFocus: (event: React.FocusEvent) => {
        if (!arrow.current) return;
        arrow.current = null;
        // Handle this move once, even if Radix also saw the keydown.
        event.preventDefault();
        if (v !== value) onChange(v);
      },
    }),
  };
}

/** Two to five choices side by side: a view switch or a filter. */
export function Segmented<V extends string>({
  value,
  onChange,
  options,
  label,
  className,
}: {
  value: V;
  onChange: (v: V) => void;
  options: Choice<V>[];
  label: string;
  className?: string;
}) {
  const keys = useArrowChoice(value, onChange);
  return (
    <R.Root
      {...keys.root}
      aria-label={label}
      value={value}
      onValueChange={(v) => onChange(v as V)}
      orientation="horizontal"
      className={cx(
        "inline-flex min-h-8 max-w-full flex-wrap items-stretch rounded-md border border-line-strong bg-surface p-0.5 touch:min-h-10",
        className,
      )}
    >
      {options.map((o) => (
        <R.Item
          {...keys.item(o.value)}
          key={o.value}
          value={o.value}
          disabled={o.disabled}
          className="inline-flex min-h-[26px] min-w-0 grow items-center justify-center gap-1.5 rounded-sm px-2.5 py-0.5 text-sm text-fg2 transition-colors hover:text-fg touch:min-h-[34px] data-[state=checked]:bg-press data-[state=checked]:font-medium data-[state=checked]:text-fg disabled:opacity-45"
        >
          {o.icon}
          {o.label}
        </R.Item>
      ))}
    </R.Root>
  );
}

/** One of a few options that each need a sentence. */
export function Choices<V extends string>({
  value,
  onChange,
  options,
  label,
}: {
  value: V | null | undefined;
  onChange: (v: V) => void;
  options: Choice<V>[];
  label: string;
}) {
  const keys = useArrowChoice(value, onChange);
  return (
    <R.Root
      {...keys.root}
      aria-label={label}
      value={value ?? ""}
      onValueChange={(v) => onChange(v as V)}
      className="flex flex-col"
    >
      {options.map((o) => (
        <R.Item
          {...keys.item(o.value)}
          key={o.value}
          value={o.value}
          disabled={o.disabled}
          className="group flex items-start gap-3 rounded-md px-2 py-2 text-left hover:bg-hover disabled:opacity-45"
        >
          <span className="mt-0.75 grid size-3.5 shrink-0 place-items-center rounded-full border border-field bg-surface group-data-[state=checked]:border-accent">
            <R.Indicator className="block size-1.75 rounded-full bg-accent" />
          </span>
          {o.icon}
          <span className="min-w-0">
            <span className="block font-medium">{o.label}</span>
            {o.hint && <span className="block text-sm text-fg2">{o.hint}</span>}
          </span>
        </R.Item>
      ))}
    </R.Root>
  );
}

const currencySymbol = (currency: string) =>
  new Intl.NumberFormat("en-IN", { style: "currency", currency, currencyDisplay: "narrowSymbol" })
    .formatToParts(0)
    .find((p) => p.type === "currency")?.value ?? currency;

/**
 * Reads a typed amount as whole minor units, `1,250.5` as 125050 paise. What is not certainly an amount
 * gives `null` and is never guessed: `12,50` is not 1,250. The engine reads amounts by the same rule
 * (`Money::parse`).
 */
export function parseMoney(text: string, currency: string): Money | null {
  const places = minorDigits(currency);
  const typed = text.trim();
  const symbol = currencySymbol(currency);
  const body = typed.startsWith(symbol) ? typed.slice(symbol.length).trim() : typed;
  const m = /^(\d{1,12}|\d{1,3}(?:[,\s]\d{2,3})*[,\s]\d{3})(?:\.(\d+))?$/.exec(body);
  if (!m || (m[2]?.length ?? 0) > places) return null;
  const whole = m[1]!.replace(/[,\s]/g, "");
  return whole.length > 12
    ? null
    : { minor: Number(`${whole}${(m[2] ?? "").padEnd(places, "0")}`), currency };
}
/** An amount. Gives `null` while what is typed is not one. */
export function MoneyInput({
  value,
  onChange,
  currency,
  ...rest
}: Omit<ComponentProps<"input">, "value" | "onChange"> & {
  value: Money | null;
  onChange: (m: Money | null) => void;
  currency: string;
}) {
  const [text, setText] = useState(value ? String(value.minor / 10 ** minorDigits(currency)) : "");
  const symbol = new Intl.NumberFormat("en-IN", { style: "currency", currency }).formatToParts(0);
  return (
    <div className="relative">
      <span className="pointer-events-none absolute left-2.5 top-1/2 -translate-y-1/2 text-mute" aria-hidden>
        {symbol.find((p) => p.type === "currency")?.value}
      </span>
      <Input
        inputMode="decimal"
        autoComplete="off"
        value={text}
        onChange={(e) => {
          setText(e.target.value);
          onChange(parseMoney(e.target.value, currency));
        }}
        className="nums pl-7!"
        {...rest}
      />
    </div>
  );
}
