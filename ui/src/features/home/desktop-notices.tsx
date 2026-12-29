/** Tells the computer that something waits for the person, while they are in another window. */
import { useEffect, useRef } from "react";
import { useHas, useOp } from "@/engine";
import { replyHeading } from "@/features/approvals/who";
import { useAgents } from "@/features/agents/use-agents";
import { t, language } from "@/i18n";
import { prefs, useStore } from "@/kit";
import { browserNotice } from "./notice-delivery";
import { go } from "@/shell/router";
import { type Need, useNeedsYou } from "./use-needs-you";

const words = (n: Need): string =>
  n.kind === "approval"
    ? (replyHeading(n.approval) ?? n.approval.summary)
    : n.kind === "wait"
      ? n.run.title
      : n.task.title;

/** The agents whose work it is, so each one's own choice (Details, "When it may tell you") counts. */
const whose = (n: Need): string[] =>
  n.kind === "approval" ? n.approval.agents : n.kind === "wait" ? [n.run.agent_id] : [n.task.agent_id ?? ""];

export function DesktopNotices() {
  const on = useStore(prefs, (p) => p.desktopNotices);
  const { list, cardsReady: ready } = useNeedsYou();
  const { byId } = useAgents();
  const central = useHas("notices.list");
  const notices = useOp("notices.list", { language: language() }, { enabled: on && central, every: 30000 });
  const quiet = central && notices.data?.quiet !== false;
  const told = useRef<Set<string> | null>(null);
  const finished = useOp("runs.list", { state: "done", limit: 20 }, { topics: ["messages"] });
  const seenDone = useRef<Set<string> | null>(null);
  // "Whenever it finishes": a piece of work that ended since this was opened, by an agent that says so.
  useEffect(() => {
    if (!finished.data) return;
    const fresh = seenDone.current ? finished.data.filter((r) => !seenDone.current?.has(r.id)) : [];
    seenDone.current = new Set(finished.data.map((r) => r.id));
    if (!on || quiet || document.hasFocus()) return;
    const mayFinish = fresh.filter((r) => {
      const agent = byId.get(r.agent_id);
      return (agent?.reader_notify ?? agent?.notify) === "everything";
    });
    for (const r of mayFinish.slice(0, 3)) {
      const note = browserNotice(t("Finished"), r.title, r.id, "agent_done");
      if (!note) continue;
      note.onclick = () => {
        window.focus();
        go(`/chat/${r.conversation_id}`);
        note.close();
      };
    }
  }, [finished.data, on, byId, quiet]);
  useEffect(() => {
    if (!ready) return;
    // An agent set to "never" does not disturb; with several in it, one that may is enough.
    const mayTell = (n: Need) => {
      const who = whose(n).map((id) => {
        const agent = byId.get(id);
        return agent?.reader_notify ?? agent?.notify ?? "needs_you";
      });
      return who.length === 0 || who.some((w) => w !== "nothing");
    };
    const requests = list.filter((n) => n.kind !== "overdue");
    const fresh = told.current ? requests.filter((n) => !told.current?.has(n.key) && mayTell(n)) : [];
    // What was already waiting when the app opened is on Home, not news.
    told.current = new Set(requests.map((n) => n.key));
    if (!on || quiet || document.hasFocus()) return;
    for (const n of fresh.slice(0, 3)) {
      // Requests are told by `NoticesPoll`, grouped, kept to the quiet hours and taken back when answered.
      if (n.kind === "approval" && (n.approval.state !== "pending" || central)) continue;
      const note = browserNotice(t("This needs you"), words(n), n.key);
      if (!note) continue;
      note.onclick = () => {
        window.focus();
        go("/");
        note.close();
      };
    }
  }, [list, ready, on, byId, central, quiet]);
  return null;
}
