/** One place to stop everything agents are doing, saying first what that is. */
import { Square } from "lucide-react";
import { useEffect, useEffectEvent, useRef } from "react";
import { type Agent, asError, type Run, useAction, useCall, useOp, useWorkspace } from "@/engine";
import { t, tn } from "@/i18n";
import { Button, confirm, toast, toastError } from "@/kit";
import { useMay } from "@/shell/role";
import { agentName } from "./names";

const stopAllEvent = "chausar:stop-all";
let asking = false;

/** Ask the focused window's mounted host to review and confirm stopping all running agents. */
export function requestStopAll() {
  window.dispatchEvent(new Event(stopAllEvent));
}

function useStopAllAsk() {
  const may = useMay("runs.stop");
  const mayRef = useRef(may);
  const call = useCall();
  const ws = useWorkspace();
  const mounted = useRef(false);
  useEffect(() => {
    mayRef.current = may;
  }, [may]);
  useEffect(() => {
    mounted.current = true;
    return () => {
      mounted.current = false;
    };
  }, [call, ws.id]);
  const stop = useAction("runs.stop", {
    onSuccess: (r) => toast(tn(r.stopped, "Stopped 1 piece of work", "Stopped {n} pieces of work")),
  });
  const ask = async () => {
    // Look again at the moment of asking: the list in the dialog is what really gets stopped.
    if (asking || !mayRef.current || stop.isPending) return;
    asking = true;
    try {
      const agentsRequest = call("agents.list", { include_archived: true }).catch(() => [] as Agent[]);
      const now: Run[] = [];
      for (;;) {
        const batch = await call("runs.list", { open: true, limit: 500, before_id: now.at(-1)?.id });
        if (!mounted.current || !mayRef.current) return;
        now.push(...batch);
        if (batch.length < 500) break;
      }
      if (!now.length) return toast(t("Nothing is running"));
      const agents = await agentsRequest;
      if (
        !mounted.current ||
        !mayRef.current ||
        document.hidden ||
        document.querySelector(
          '[role="dialog"]:not([data-state="closed"]), [role="alertdialog"], [data-chat-recording], [data-shortcut-recording]',
        )
      )
        return;
      const byId = new Map(agents.map((a) => [a.id, a]));
      const who = [...new Set(now.map((r) => agentName(byId.get(r.agent_id))))];
      const count = (s: string) => now.filter((r) => r.state === s).length;
      const parts = [
        count("working") + count("checking") > 0 &&
          tn(count("working") + count("checking"), "1 working now", "{n} working now"),
        count("waiting") > 0 &&
          tn(count("waiting"), "1 waiting for an answer or a time", "{n} waiting for an answer or a time"),
        count("queued") > 0 && tn(count("queued"), "1 waiting its turn", "{n} waiting their turn"),
        count("blocked") > 0 && tn(count("blocked"), "1 stuck", "{n} stuck"),
      ].filter(Boolean);
      const yes = await confirm({
        title: t("Stop everything?"),
        about: (
          <div className="flex flex-col gap-2">
            <p className="font-medium wrap-anywhere">{ws.name}</p>
            <p>
              {tn(
                now.length,
                "This stops 1 piece of work by {who}",
                "This stops {n} pieces of work by {who}",
                {
                  who: who.join(", "),
                },
              )}
              {` (${parts.join(", ")}).`}
            </p>
            <p>
              {t(
                "It stops even while an AI is answering, and what an agent started for another goes with it. Messages waiting in a conversation stay until you carry on there. Routines and workflows keep their own schedule.",
              )}
            </p>
          </div>
        ),
        action: t("Stop everything"),
        danger: true,
      });
      if (yes && mounted.current && mayRef.current)
        stop.mutate({ all: true, expected_run_ids: now.map((run) => run.id) });
    } catch (error) {
      toastError(asError(error));
    } finally {
      asking = false;
    }
  };
  return { may, ask, busy: stop.isPending };
}

/** What is going on now, and the dialog that stops it. `ask` is empty when there is nothing to stop. */
export function useStopAll() {
  const s = useStopAllAsk();
  const runs = useOp("runs.list", { open: true, limit: 500 }, { topics: ["messages", "tasks"] });
  return { ...s, count: (runs.data ?? []).length };
}

export function StopAllButton() {
  const s = useStopAll();
  if (!s.may || s.count === 0) return null;
  return (
    <Button icon={Square} busy={s.busy} onClick={() => void s.ask()}>
      <span className="narrow:sr-only">{t("Stop everything")}</span>
    </Button>
  );
}

/** Mounted across the desk so the fixed shortcut, command menu and app menu confirm in place. */
export function StopAllHost() {
  const s = useStopAllAsk();
  const trigger = useEffectEvent(() => {
    if (
      !s.may ||
      document.hidden ||
      document.querySelector('[role="alertdialog"], [data-chat-recording], [data-shortcut-recording]')
    )
      return;
    void s.ask();
  });
  useEffect(() => {
    window.addEventListener(stopAllEvent, trigger);
    return () => window.removeEventListener(stopAllEvent, trigger);
  }, []);
  return null;
}
