import type { LucideIcon } from "lucide-react";
import { Slot } from "radix-ui";
import type { ComponentProps, ReactNode } from "react";
import { cx } from "./cx";
import { Keys } from "./keys";
import { Tip } from "./overlay";
import { Spinner } from "./status";

export type ButtonKind = "primary" | "plain" | "ghost" | "danger";
type Size = "sm" | "md" | "lg";

const base =
  "inline-flex shrink-0 select-none items-center justify-center gap-1.5 whitespace-nowrap rounded-md border font-medium transition-colors aria-disabled:opacity-50 disabled:opacity-50";
const sizes: Record<Size, string> = {
  sm: "h-7 px-2.5 text-sm touch:h-9",
  md: "h-8 px-3 text-base touch:h-10",
  lg: "h-10 px-4 text-base touch:h-11",
};
const kinds: Record<ButtonKind, string> = {
  primary:
    "border-transparent bg-accent text-accent-ink shadow-control active:shadow-none hover:not-disabled:bg-accent-strong active:not-disabled:bg-accent-strong",
  plain:
    "border-line-strong bg-surface text-fg shadow-control hover:not-disabled:bg-hover active:not-disabled:bg-press active:shadow-none",
  ghost:
    "border-transparent text-fg2 hover:not-disabled:bg-hover hover:not-disabled:text-fg active:not-disabled:bg-press",
  danger:
    "border-line-strong bg-surface text-fail hover:not-disabled:bg-fail-soft hover:not-disabled:border-transparent",
};

export type ButtonProps = ComponentProps<"button"> & {
  kind?: ButtonKind;
  size?: Size;
  icon?: LucideIcon;
  /** Shows progress and blocks a second press. Keep the label the same. */
  busy?: boolean;
  /** Why it cannot be pressed yet. Keeps the button reachable and says so on hover and focus. */
  why?: string | false | null;
  /** Style a link or other element as a button. */
  asChild?: boolean;
};

/** One primary button per view. Everything else is `plain` or `ghost`. */
export function Button({
  kind = "plain",
  size = "md",
  icon: Icon,
  busy,
  why,
  asChild,
  className,
  children,
  onClick,
  disabled,
  ...rest
}: ButtonProps) {
  const look = cx(base, sizes[size], kinds[kind], className);
  if (asChild) {
    return (
      <Slot.Root className={look} {...(rest as object)}>
        {children}
      </Slot.Root>
    );
  }
  const stopped = Boolean(why) || busy;
  const button = (
    <button
      type="button"
      className={look}
      disabled={disabled}
      aria-disabled={stopped || undefined}
      aria-busy={busy || undefined}
      onClick={stopped ? (e) => e.preventDefault() : onClick}
      {...rest}
    >
      {busy ? <Spinner /> : Icon && <Icon size={size === "sm" ? 14 : 16} strokeWidth={1.75} aria-hidden />}
      {children}
    </button>
  );
  return why ? <Tip text={why}>{button}</Tip> : button;
}

export type IconButtonProps = Omit<ComponentProps<"button">, "children" | "title"> & {
  icon: LucideIcon;
  /** Read aloud and shown on hover. */
  label: string;
  shortcut?: string;
  size?: Size;
  kind?: ButtonKind;
  pressed?: boolean;
  /** Hide the hover label, for buttons that open a menu with the same name. */
  plainTip?: boolean;
};
export function IconButton({
  icon: Icon,
  label,
  shortcut,
  size = "md",
  kind = "ghost",
  pressed,
  className,
  plainTip,
  ...rest
}: IconButtonProps) {
  const box = { sm: "w-7 touch:w-9", md: "w-8 touch:w-10", lg: "w-10 touch:w-11" }[size];
  const button = (
    <button
      type="button"
      aria-label={label}
      aria-pressed={pressed}
      className={cx(
        base,
        sizes[size],
        kinds[kind],
        box,
        "px-0!",
        pressed && "bg-accent-soft! text-accent-text!",
        className,
      )}
      {...rest}
    >
      <Icon size={size === "sm" ? 15 : 17} strokeWidth={1.75} aria-hidden />
    </button>
  );
  if (plainTip) return button;
  return (
    <Tip
      text={
        <TipWithKeys label={label} shortcut={shortcut}>
          {null}
        </TipWithKeys>
      }
    >
      {button}
    </Tip>
  );
}
function TipWithKeys({ label, shortcut }: { label: string; shortcut?: string; children: ReactNode }) {
  return (
    <span className="flex items-center gap-2">
      {label}
      {shortcut && <Keys combo={shortcut} />}
    </span>
  );
}
