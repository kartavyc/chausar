import { createRef, type ReactNode, useLayoutEffect, useRef } from "react";
import { Plus } from "lucide-react";
import { t } from "@/i18n";
import { IconButton, Menu, type MenuItem, store, useStore } from "@/kit";

type Slot =
  "browser" | "computer" | "screen" | "save" | "drafts" | "audience" | "model" | "voice" | "suggest";
type Action = Extract<MenuItem, { label: string }>;

// Each composer has its own menu, including when another chat is open beside it.
// Only the menu subscribes. Closing it removes no dialogs, pickers or recordings.
export function createComposerMore() {
  return {
    items: store<Partial<Record<Slot, Action>>>(null, {}),
    trigger: createRef<HTMLButtonElement>(),
  };
}
export type ComposerMore = ReturnType<typeof createComposerMore>;

/** Contribute the trigger only, from inside the control's existing permission checks. */
export function MoreAction({
  more,
  slot,
  children,
  label,
  icon,
  hint,
  shortcut,
  disabled,
  onSelect,
}: Pick<Action, "icon" | "label" | "hint" | "shortcut" | "disabled"> & {
  more?: ComposerMore;
  slot: Slot;
  children?: ReactNode;
  onSelect: () => void;
}) {
  // Draft text and voice levels change often. Use the latest committed handler
  // without rebuilding an open menu or moving keyboard focus on every change.
  const select = useRef(onSelect);
  useLayoutEffect(() => {
    select.current = onSelect;
  });
  useLayoutEffect(() => {
    if (!more) return;
    const action: Action = {
      label,
      icon,
      hint,
      shortcut,
      disabled,
      onSelect: () => {
        if (!disabled && more.items.get()[slot] === action) select.current();
      },
    };
    more.items.set((items) => ({ ...items, [slot]: action }));
    return () => {
      more.items.set((items) => ({ ...items, [slot]: undefined }));
    };
  }, [more, slot, label, icon, hint, shortcut, disabled]);
  return more ? null : children;
}

export function ComposerMoreMenu({ more, tools }: { more: ComposerMore; tools: MenuItem[] }) {
  const items = useStore(more.items);
  const actions: MenuItem[] = [
    items.save,
    items.drafts,
    items.suggest,
    items.voice,
    "separator",
    items.browser,
    items.computer,
    items.screen,
    "separator",
    ...tools,
    "separator",
    items.model,
    items.audience,
  ];
  if (!actions.some((item) => item && item !== "separator")) return null;
  const label = t("More actions");
  return (
    <Menu
      align="start"
      side="top"
      label={label}
      items={actions}
      trigger={
        <IconButton
          ref={more.trigger}
          icon={Plus}
          label={label}
          className="size-9! rounded-full! aria-expanded:bg-hover touch:size-10! [&>svg]:size-5"
        />
      }
    />
  );
}
