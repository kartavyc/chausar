import { type ComponentProps, useEffect, useEffectEvent, useRef } from "react";
import { useAction, useHas, useWorkspace } from "@/engine";
import { useOwner } from "@/shell/role";
import { ApprovalCard } from "./card";

// A list refresh, background tab or an idle window is not a review. Count
// opening a detail panel and activity on this particular visible card only.
export function observeReview(card: HTMLElement, detail: boolean, renew: () => void) {
  let visible = false;
  let stopped = false;
  let last = -Infinity;
  const present = () => {
    if (!visible || document.visibilityState !== "visible" || !document.hasFocus()) return;
    const now = Date.now();
    if (now - last < 30_000) return;
    last = now;
    renew();
  };
  const observer = new IntersectionObserver(([entry]) => {
    if (stopped) return;
    visible = !!entry?.isIntersecting && entry.intersectionRatio > 0;
    if (detail && visible && last === -Infinity) present();
  });
  observer.observe(card);
  const activity = ["pointermove", "pointerdown", "keydown", "focusin", "wheel"];
  for (const event of activity) card.addEventListener(event, present, { passive: true });
  return () => {
    stopped = true;
    visible = false;
    observer.disconnect();
    for (const event of activity) card.removeEventListener(event, present);
  };
}

export function WatchedApproval(props: ComponentProps<typeof ApprovalCard>) {
  const { approval: a, all } = props;
  const card = useRef<HTMLDivElement>(null);
  const owner = useOwner();
  const workspace = useWorkspace().id;
  const available = useHas("approvals.watch");
  const watch = useAction("approvals.watch", { quiet: true });
  const seen = a.facts.bound;
  const enabled = owner === true && available && a.workspace_id === workspace && a.state === "pending";
  const renew = useEffectEvent(() => {
    if (enabled && seen && !watch.isPending && a.expires_at > Date.now()) {
      watch.mutate({ id: a.id, seen, expires_at: a.expires_at });
    }
  });
  useEffect(() => {
    if (enabled && seen && card.current && typeof IntersectionObserver !== "undefined") {
      return observeReview(card.current, !!all, renew);
    }
  }, [enabled, a.id, seen, all]);
  return (
    <div ref={card} className="min-w-0">
      <ApprovalCard key={JSON.stringify([workspace, a.id])} {...props} />
    </div>
  );
}
