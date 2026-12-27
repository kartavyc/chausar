import { useLayoutEffect, useRef } from "react";
import { useCall, useEvents, useHas, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { prefs, toast } from "@/kit";
import { useOwner } from "@/shell/role";

export function ReviewNotices() {
  const owner = useOwner();
  const supported = useHas("agents.background_review_notice");
  const ws = useWorkspace();
  const call = useCall();
  const session = useRef<AbortSignal | null>(null);
  useLayoutEffect(() => {
    const ctl = new AbortController();
    session.current = ctl.signal;
    return () => ctl.abort();
  }, [ws.id, owner, call]);
  useEvents((e) => {
    const mayShow = () => document.hasFocus() && !(prefs.get().noticesMutedUntil > Date.now());
    if (
      !owner ||
      !supported ||
      !mayShow() ||
      e.workspace_id !== ws.id ||
      e.topic !== "chat_suggestions" ||
      e.kind !== "ready"
    )
      return;
    const signal = session.current;
    if (!signal || signal.aborted) return;
    void call("agents.background_review_notice", { conversation_id: e.entity_id }, signal)
      .then((show) => {
        if (!signal.aborted && show && mayShow())
          toast({ title: t("A follow-up suggestion is ready."), about_key: "background-review" });
      })
      .catch(() => {});
  });
  return null;
}
