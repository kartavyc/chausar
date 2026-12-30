import { X } from "lucide-react";
import { Dialog as D, Popover as P, Tooltip as T } from "radix-ui";
import {
  type ComponentProps,
  type ReactNode,
  type RefObject,
  createContext,
  use,
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
} from "react";
import { t } from "@/i18n";
import { Button, IconButton } from "./button";
import { cx } from "./cx";
import { store, useStore } from "./store";

export const TipProvider = ({ children }: { children: ReactNode }) => (
  <T.Provider delayDuration={450} skipDelayDuration={200}>
    {children}
  </T.Provider>
);
/** A short label on hover or focus. Never the only place something is said. */
export function Tip({
  text,
  children,
  side,
}: {
  text: ReactNode;
  children: ReactNode;
  side?: "top" | "right" | "bottom" | "left";
}) {
  return (
    <T.Root>
      <T.Trigger asChild>{children}</T.Trigger>
      <T.Portal>
        <T.Content
          side={side}
          sideOffset={6}
          collisionPadding={8}
          className="anim-tip z-50 max-w-72 rounded-sm bg-fg px-2 py-1 text-sm text-bg [&_kbd]:text-inherit"
        >
          {text}
        </T.Content>
      </T.Portal>
    </T.Root>
  );
}

export const panelLook = "z-40 rounded-lg border border-line bg-surface text-fg shadow-lift outline-none";

export function Popover({
  trigger,
  children,
  align = "start",
  side,
  className,
  open,
  onOpenChange,
  label,
}: {
  trigger: ReactNode;
  children: ReactNode;
  align?: "start" | "center" | "end";
  side?: "top" | "bottom" | "left" | "right";
  className?: string;
  open?: boolean;
  onOpenChange?: (open: boolean) => void;
  label?: string;
}) {
  return (
    <P.Root open={open} onOpenChange={onOpenChange}>
      <P.Trigger asChild>{trigger}</P.Trigger>
      <P.Portal>
        <P.Content
          aria-label={label}
          align={align}
          side={side}
          sideOffset={6}
          collisionPadding={8}
          className={cx(
            "anim-pop",
            panelLook,
            "max-h-(--radix-popover-content-available-height) overflow-auto p-3",
            className,
          )}
        >
          {children}
        </P.Content>
      </P.Portal>
    </P.Root>
  );
}
export const PopoverClose = P.Close;

type DialogProps = {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  title: string;
  /** One line under the title when the title alone does not say what will happen. */
  about?: ReactNode;
  children?: ReactNode;
  /** Buttons, main one last. */
  actions?: ReactNode;
  width?: "sm" | "md" | "lg";
  onOpenAutoFocus?: ComponentProps<typeof D.Content>["onOpenAutoFocus"];
  onCloseAutoFocus?: ComponentProps<typeof D.Content>["onCloseAutoFocus"];
  /** Where focus goes back to when it closes, for a dialog opened without a trigger of its own. */
  returnTo?: RefObject<HTMLElement | null>;
};
const widths = { sm: "max-w-[26rem]", md: "max-w-[34rem]", lg: "max-w-[48rem]" };

/**
 * The last thing that had focus outside any window. A window can take focus before it is told it
 * opened (a field with autoFocus), so this is what it gives focus back to.
 */
let lastOutside: HTMLElement | null = null;
if (typeof document !== "undefined")
  document.addEventListener(
    "focusin",
    (e) => {
      const el = e.target;
      if (!(el instanceof HTMLElement) || el.closest("[role=dialog],[role=alertdialog]")) return;
      // The menu item disappears when its dialog opens. Keep the button that opened the menu.
      const menu = el.closest('[role="menu"]');
      const trigger = menu?.getAttribute("aria-labelledby");
      const button = trigger && document.getElementById(trigger);
      if (button && button.getAttribute("aria-haspopup") === "menu") lastOutside = button;
      else if (!menu) lastOutside = el;
    },
    true,
  );

/** What scrolls in a window. With nothing in it to stop at, it is a stop itself, so the arrow keys can scroll it. */
function Body({ children }: { children: ReactNode }) {
  const ref = useRef<HTMLDivElement>(null);
  const [stop, setStop] = useState(false);
  useEffect(() => {
    const el = ref.current;
    if (!el) return;
    const look = () =>
      setStop(
        el.scrollHeight > el.clientHeight + 1 &&
          !el.querySelector("a[href],button:not(:disabled),input,select,textarea,[tabindex='0']"),
      );
    look();
    const size = new ResizeObserver(look);
    size.observe(el);
    const more = new MutationObserver(look);
    more.observe(el, { childList: true, subtree: true });
    return () => {
      size.disconnect();
      more.disconnect();
    };
  }, []);
  return (
    <div ref={ref} tabIndex={stop ? 0 : undefined} className="min-h-0 flex-1 overflow-auto px-5 py-4">
      {children}
    </div>
  );
}

/** An enclosing layout can defer moving a form to another React tree until it closes. */
export const DialogScope = createContext<(() => () => void) | null>(null);

// A nested dialog can already be on screen while the document Escape listener
// still belongs to its parent. Register the child before that first paint.
const ChildDialog = createContext<RefObject<(() => void) | null> | null>(null);

/** For a decision or a short form. On a phone it rises from the bottom. */
export function Dialog({
  open,
  onOpenChange,
  title,
  about,
  children,
  actions,
  width = "md",
  onOpenAutoFocus,
  onCloseAutoFocus,
  returnTo,
}: DialogProps) {
  const keepLayout = use(DialogScope);
  const parentRef = use(ChildDialog);
  const child = useRef<(() => void) | null>(null);
  useLayoutEffect(() => {
    if (!open || !parentRef) return;
    const dismiss = () => {
      if (child.current) child.current();
      else onOpenChange(false);
    };
    parentRef.current = dismiss;
    return () => {
      if (parentRef.current === dismiss) parentRef.current = null;
    };
  }, [parentRef, open, onOpenChange]);
  useLayoutEffect(() => {
    if (open && keepLayout) return keepLayout();
  }, [open, keepLayout]);
  // Whatever had focus outside when it first showed opened it, trigger or not.
  const [opener] = useState(() => ({ current: lastOutside }));
  return (
    <D.Root open={open} onOpenChange={onOpenChange}>
      <D.Portal>
        <D.Overlay data-sheet-backdrop="" className="anim-fade fixed inset-0 z-40 bg-scrim" />
        <D.Content
          onOpenAutoFocus={onOpenAutoFocus}
          onEscapeKeyDown={(event) => {
            if (event.defaultPrevented || !child.current) return;
            event.preventDefault();
            child.current();
          }}
          onCloseAutoFocus={(e) => {
            onCloseAutoFocus?.(e);
            if (e.defaultPrevented) return;
            const back = returnTo?.current ?? opener.current;
            if (!back?.isConnected) return;
            e.preventDefault();
            // Radix defers this callback. The user may already be navigating outside the dialog.
            const active = document.activeElement;
            if (
              active &&
              active !== document.body &&
              active !== document.documentElement &&
              !(e.currentTarget as HTMLElement).contains(active) &&
              // A confirmation can still hold focus while it and its parent both exit.
              !active.closest('[role="dialog"][data-state="closed"]')
            )
              return;
            back.focus();
          }}
          {...(about ? {} : { "aria-describedby": undefined })}
          className={cx(
            "anim-sheet fixed left-1/2 top-[12vh] z-40 flex max-h-[80vh] w-[calc(100vw-2rem)] -translate-x-1/2 flex-col [--sheet-x:0] [--sheet-y:8px]",
            "narrow:bottom-0 narrow:left-0 narrow:top-auto narrow:max-h-[calc(100dvh-5.5rem-env(safe-area-inset-top))] narrow:w-full narrow:max-w-none narrow:translate-x-0 narrow:rounded-b-none",
            panelLook,
            widths[width],
          )}
        >
          <header className="flex items-start gap-3 px-5 pt-4">
            <div className="min-w-0 flex-1">
              <D.Title className="text-lg font-semibold wrap-anywhere">{title}</D.Title>
              {about && <D.Description className="mt-1 text-fg2">{about}</D.Description>}
            </div>
            <D.Close asChild>
              <IconButton
                icon={X}
                label={t("Close")}
                size="sm"
                className="-mr-1.5 touch:-mt-1.5"
                plainTip
                onKeyDown={(event) => {
                  // Focus can reach Close before the dialog installs its document Escape listener.
                  if (
                    event.key !== "Escape" ||
                    event.defaultPrevented ||
                    event.nativeEvent.isComposing ||
                    event.keyCode === 229
                  )
                    return;
                  event.preventDefault();
                  onOpenChange(false);
                }}
              />
            </D.Close>
          </header>
          <ChildDialog value={child}>
            <Body>{children}</Body>
            {actions && (
              <footer className="flex flex-wrap justify-end gap-2 border-t border-line px-5 py-3 narrow:pb-[calc(0.75rem+env(safe-area-inset-bottom))]">
                {actions}
              </footer>
            )}
          </ChildDialog>
        </D.Content>
      </D.Portal>
    </D.Root>
  );
}

/** Slides in from the side and keeps the screen behind it in view. */
export function Sheet({
  open,
  onOpenChange,
  onCloseAutoFocus,
  title,
  side = "right",
  children,
  className,
}: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  onCloseAutoFocus?: ComponentProps<typeof D.Content>["onCloseAutoFocus"];
  title: string;
  side?: "left" | "right";
  children: ReactNode;
  className?: string;
}) {
  return (
    <D.Root open={open} onOpenChange={onOpenChange}>
      <D.Portal>
        <D.Overlay data-sheet-backdrop="" className="anim-fade fixed inset-0 z-40 bg-scrim" />
        <D.Content
          onCloseAutoFocus={onCloseAutoFocus}
          aria-describedby={undefined}
          className={cx(
            "anim-sheet fixed inset-y-0 z-40 flex w-[min(28rem,92vw)] flex-col border-line bg-bg shadow-lift outline-none",
            side === "right" ? "right-0 border-l" : "left-0 border-r [--sheet-x:-16px]",
            className,
          )}
        >
          <D.Title className="sr-only">{title}</D.Title>
          {children}
        </D.Content>
      </D.Portal>
    </D.Root>
  );
}

// --- asking before something that cannot be undone -------------------------------------------------

type Ask = { title: string; about?: ReactNode; action: string; danger?: boolean };
type Confirmation = Ask & { answer: (yes: boolean) => void; returnTo: RefObject<HTMLElement | null> };
const asking = store<{ ask: Confirmation | null }>(null, { ask: null });

/** `if (await confirm({ title: "Delete 3 files?", action: "Delete", danger: true })) ...` */
export function confirm(ask: Ask): Promise<boolean> {
  return new Promise((resolve) =>
    asking.set({
      ask: {
        ...ask,
        // The host is permanent. Capture the opener for this decision, including nested dialogs.
        returnTo: {
          current:
            document.activeElement instanceof HTMLElement && document.activeElement !== document.body
              ? document.activeElement
              : lastOutside,
        },
        answer: (yes) => {
          asking.set({ ask: null });
          resolve(yes);
        },
      },
    }),
  );
}
export function ConfirmHost() {
  const { ask } = useStore(asking);
  // Keep the words while it closes.
  const [last, setLast] = useState(ask);
  if (ask && ask !== last) setLast(ask);
  const shown = ask ?? last;
  return (
    <Dialog
      open={ask !== null}
      returnTo={shown?.returnTo}
      onOpenChange={(o) => !o && ask?.answer(false)}
      title={shown?.title ?? ""}
      about={shown?.about}
      width="sm"
      actions={
        <>
          <Button onClick={() => ask?.answer(false)}>{t("Cancel")}</Button>
          <Button
            kind="primary"
            autoFocus
            className={shown?.danger ? "bg-fail! text-bg! hover:brightness-95" : undefined}
            onClick={() => ask?.answer(true)}
          >
            {shown?.action}
          </Button>
        </>
      }
    />
  );
}
