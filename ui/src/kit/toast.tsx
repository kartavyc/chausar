import { X } from "lucide-react";
import { Toast as T } from "radix-ui";
import type { EngineError } from "@/engine";
import { t } from "@/i18n";
import { said } from "@/i18n/said";
import { Button, IconButton } from "./button";
import { store, useStore } from "./store";
import { advice } from "./states";
import { StateIcon, type Tone } from "./status";

export type Notice = {
  id: number;
  title: string;
  about?: string | null;
  tone?: Tone;
  action?: { label: string; run: () => void };
  /** Stay until dismissed. Errors do. */
  stay?: boolean;
  /** What the note is about, such as one site. A newer note about the same thing takes the older one's place. */
  about_key?: string;
};
const notices = store<{ list: Notice[] }>(null, { list: [] });
let next = 1;

/** A brief note about something that just happened. Offer undo here instead of asking first. */
export function toast(n: Omit<Notice, "id"> | string) {
  const notice = { id: next++, ...(typeof n === "string" ? { title: n } : n) };
  const key = notice.about_key;
  notices.set((v) => ({
    list: [...v.list.filter((x) => !key || x.about_key !== key).slice(-2), notice],
  }));
  return notice.id;
}
export function toastError(e: Pick<EngineError, "message" | "recovery">, action?: Notice["action"]) {
  return toast({
    title: said(e.message),
    about: said(advice(e.recovery)),
    tone: "trouble",
    stay: true,
    action,
  });
}
export const dismissToast = (id: number) => notices.set((v) => ({ list: v.list.filter((n) => n.id !== id) }));

export function ToastHost() {
  const { list } = useStore(notices);
  return (
    <T.Provider swipeDirection="right" label={t("Notice")}>
      {list.map((n) => (
        <T.Root
          key={n.id}
          type={n.tone === "trouble" ? "foreground" : "background"}
          duration={n.stay ? 20_000 : 5_000}
          onOpenChange={(o) => !o && setTimeout(() => dismissToast(n.id), 100)}
          className="anim-sheet flex items-start gap-3 rounded-lg border border-line bg-surface p-3 shadow-lift data-[swipe=move]:translate-x-(--radix-toast-swipe-move-x)"
        >
          {n.tone && <StateIcon tone={n.tone} size={17} className="mt-0.5" />}
          <div className="min-w-0 flex-1">
            <T.Title className="font-medium">{n.title}</T.Title>
            {n.about && <T.Description className="text-sm text-fg2">{n.about}</T.Description>}
          </div>
          {n.action && (
            <T.Action asChild altText={n.action.label}>
              <Button size="sm" onClick={n.action.run}>
                {n.action.label}
              </Button>
            </T.Action>
          )}
          <T.Close asChild>
            <IconButton icon={X} label={t("Dismiss")} size="sm" className="-mr-1" plainTip />
          </T.Close>
        </T.Root>
      ))}
      <T.Viewport className="fixed bottom-4 right-4 z-50 flex w-[min(24rem,calc(100vw-2rem))] flex-col gap-2 outline-none narrow:bottom-[calc(4.5rem+env(safe-area-inset-bottom))] toasts" />
    </T.Provider>
  );
}
