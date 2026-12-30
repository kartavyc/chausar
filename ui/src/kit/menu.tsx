import { Check, ChevronRight, type LucideIcon } from "lucide-react";
import { ContextMenu as C, DropdownMenu as M } from "radix-ui";
import { Fragment, type ReactNode, useState } from "react";
import { cx } from "./cx";
import { Keys } from "./keys";
import { panelLook } from "./overlay";

/** One line of a menu. The same list drives a button menu and a right-click menu. */
export type MenuItem =
  | {
      label: string;
      icon?: LucideIcon;
      /** A few words under the label when the choice needs them. */
      hint?: string;
      shortcut?: string;
      danger?: boolean;
      disabled?: boolean;
      checked?: boolean;
      onSelect?: () => void;
      items?: MenuItem[];
    }
  | "separator"
  | { heading: string }
  | false
  | null
  | undefined;

type Parts = Pick<
  typeof M,
  "Item" | "Separator" | "Label" | "Sub" | "SubTrigger" | "SubContent" | "Portal" | "CheckboxItem"
>;
const look = cx(
  panelLook,
  "anim-menu min-w-48 max-w-80 overflow-auto p-1 max-h-[min(28rem,var(--radix-popper-available-height))]",
);
const row =
  "flex select-none items-center gap-2.5 rounded-sm px-2 py-1.5 outline-none data-highlighted:bg-hover data-disabled:opacity-45 touch:py-2.5";

function Items({ items, with: X }: { items: MenuItem[]; with: Parts }) {
  const hasIcons = items.some(
    (i) => i && typeof i === "object" && "label" in i && (i.icon || i.checked !== undefined),
  );
  // A line only between two groups: none at either end, never two together, even when items drop out.
  const lone = (n: number) => {
    const before = items.slice(0, n).findLast(Boolean);
    const after = items.slice(n + 1).find(Boolean);
    return !before || before === "separator" || !after;
  };
  return items.map((i, n) => {
    if (!i) return null;
    if (i === "separator" && lone(n)) return null;
    if (i === "separator") return <X.Separator key={n} className="my-1 h-px bg-line" />;
    if ("heading" in i)
      return (
        <X.Label key={n} className="px-2 pb-1 pt-2 text-xs font-medium text-mute">
          {i.heading}
        </X.Label>
      );
    const Icon = i.checked ? Check : i.icon;
    const body = (
      <>
        {hasIcons && (
          <span className="flex w-4 shrink-0 justify-center text-mute">
            {Icon && (
              <Icon size={16} strokeWidth={1.75} aria-hidden className={i.danger ? "text-fail" : undefined} />
            )}
          </span>
        )}
        <span className="min-w-0 flex-1">
          <span className="block truncate">{i.label}</span>
          {i.hint && <span className="block text-sm text-mute">{i.hint}</span>}
        </span>
        {i.shortcut && <Keys combo={i.shortcut} className="pl-4" />}
      </>
    );
    const cls = cx(row, i.danger && "text-fail data-highlighted:bg-fail-soft");
    if (i.items)
      return (
        <X.Sub key={n}>
          <X.SubTrigger className={cx(cls, "data-[state=open]:bg-hover")} disabled={i.disabled}>
            {body}
            <ChevronRight size={14} className="-mr-1 text-mute" aria-hidden />
          </X.SubTrigger>
          <X.Portal>
            <X.SubContent className={look} sideOffset={2} collisionPadding={8}>
              <Items items={i.items} with={X} />
            </X.SubContent>
          </X.Portal>
        </X.Sub>
      );
    if (i.checked !== undefined)
      return (
        <X.CheckboxItem
          key={n}
          checked={i.checked}
          className={cls}
          disabled={i.disabled}
          onSelect={i.onSelect}
        >
          {body}
        </X.CheckboxItem>
      );
    return (
      <X.Item key={n} className={cls} disabled={i.disabled} onSelect={i.onSelect}>
        {body}
      </X.Item>
    );
  });
}

/** An overlay that closes after another has taken focus must leave the new focus intact. */
export function preserveMovedFocus(event: Event) {
  const active = document.activeElement;
  if (
    active &&
    active !== document.body &&
    active !== document.documentElement &&
    !(event.currentTarget as HTMLElement).contains(active)
  )
    event.preventDefault();
}

export function Menu({
  trigger,
  items,
  align = "end",
  side,
  label,
  open,
  onOpenChange,
}: {
  trigger: ReactNode;
  items: MenuItem[];
  align?: "start" | "center" | "end";
  side?: "top" | "right" | "bottom" | "left";
  label?: string;
  open?: boolean;
  onOpenChange?: (o: boolean) => void;
}) {
  return (
    <M.Root modal={false} open={open} onOpenChange={onOpenChange}>
      <M.Trigger asChild>{trigger}</M.Trigger>
      <M.Portal>
        <M.Content
          aria-label={label}
          onCloseAutoFocus={preserveMovedFocus}
          align={align}
          side={side}
          sideOffset={4}
          collisionPadding={8}
          className={look}
        >
          <Items items={items} with={M} />
        </M.Content>
      </M.Portal>
    </M.Root>
  );
}

/** Right click, or press and hold on touch. Always offer the same actions somewhere visible too. */
export function ContextMenu({
  items,
  children,
  allowOpen,
  keepMounted = false,
}: {
  items: MenuItem[];
  children: ReactNode;
  allowOpen?: () => boolean;
  /** Preserve interactive children when the menu becomes available mid-reply. */
  keepMounted?: boolean;
}) {
  const [open, setOpen] = useState(false);
  const enabled = items.some(Boolean);
  if (!enabled && !keepMounted) return <Fragment>{children}</Fragment>;
  if (!enabled && open) setOpen(false);
  return (
    <C.Root
      modal={false}
      open={allowOpen || keepMounted ? enabled && open : undefined}
      onOpenChange={
        allowOpen || keepMounted
          ? (next) => {
              if (!next || (enabled && (!allowOpen || allowOpen()))) setOpen(next);
            }
          : undefined
      }
    >
      <C.Trigger asChild disabled={!enabled}>
        {children}
      </C.Trigger>
      {enabled && (
        <C.Portal>
          <C.Content
            className={look}
            collisionPadding={8}
            onCloseAutoFocus={allowOpen ? preserveMovedFocus : undefined}
          >
            <Items items={items} with={C as unknown as Parts} />
          </C.Content>
        </C.Portal>
      )}
    </C.Root>
  );
}
