/**
 * What the computer says by itself, on this screen or device: one notice per open thing, in every
 * workspace this person may see, as the engine lists it (`notices.list`). Several requests at once
 * are one notice, nothing pops up in the quiet hours, and a notice whose thing is settled is taken
 * away. Inside the desktop app the shell shows them natively, so this stays out there. A daily
 * briefing is shown only by whichever screen or device marks it shown first.
 */
import { useQueries } from "@tanstack/react-query";
import { useEffect, useRef } from "react";
import type { NoticeLine, NoticesNow } from "@/contracts";
import { useEngine, useHas, useOp, useWorkspace } from "@/engine";
import { language } from "@/i18n";
import { said } from "@/i18n/said";
import { prefs, toast, useStore } from "@/kit";
import { browserNotice, canNotify, useMuted } from "./notice-delivery";
import { clickFor, useOpenNotice } from "./notice-open";

const EVERY = 30_000;

export function NoticesPoll() {
  const on = useStore(prefs, (p) => p.desktopNotices);
  const previews = useStore(prefs, (p) => p.noticePreviews);
  const until = useStore(prefs, (p) => p.noticesMutedUntil);
  const muted = useMuted(until);
  const shell = typeof window !== "undefined" && Boolean(window.__TAURI__);
  const has = useHas("notices.list") && !shell;
  const engine = useEngine();
  const openNotice = useOpenNotice();
  const here = useWorkspace().id;
  const spaces = useOp("workspaces.list", {}, { enabled: has });
  const lang = language();
  const replyTitles = on && previews && !muted;
  const request = { language: lang, ...(replyTitles ? { reply_titles: true } : {}) };
  const activeSpaces = (spaces.data ?? []).filter((w) => w.state === "active");
  const lists = useQueries({
    queries: activeSpaces.map((w) => ({
      queryKey: ["notices.list", w.id, lang, replyTitles],
      queryFn: () => engine.call("notices.list", request, { workspace: w.id }),
      refetchInterval: EVERY,
      refetchIntervalInBackground: on,
      enabled: has,
      meta: {
        topics: [
          "approvals",
          "briefings",
          "insights",
          "sites",
          "tasks",
          "devices",
          "agents",
          "runs",
          "messages",
          "providers",
          "routines",
        ],
      },
    })),
  });
  const all: NoticesNow[] = spaces.isSuccess
    ? lists.flatMap((q, i) =>
        q.isSuccess && q.data.workspace_id === activeSpaces[i]?.id && typeof q.data.quiet === "boolean"
          ? [q.data]
          : [],
      )
    : [];
  const ready = has && spaces.isSuccess && lists.every((q) => !q.isPending);
  const told = useRef<Set<string> | null>(null);
  const showing = useRef(new Map<string, Notification>());
  useEffect(() => {
    const open = showing.current;
    return () => {
      for (const note of open.values()) note.close();
      open.clear();
    };
  }, [on, previews, muted]);

  const stamp = all
    .map((n) => `${n.workspace_id}:${n.quiet}:${n.list.map((l) => l.things.join()).join("|")}`)
    .join(";");

  useEffect(() => {
    if (!ready) {
      for (const note of showing.current.values()) note.close();
      showing.current.clear();
      return;
    }
    const first = told.current === null;
    const seen = (told.current ??= new Set());
    const open = new Set<string>();
    const allowed = canNotify();
    let disposed = false;
    for (const now of all) {
      for (const n of now.list) {
        const signIn = n.kind === "ai_sign_in";
        const tag = signIn ? `${n.key}:${n.things[0]}` : `${now.workspace_id}:${n.key}`;
        open.add(tag);
        const things = n.things.map((t) => `${now.workspace_id}:${t}`);
        const news = things.some((t) => !seen.has(t));
        // What was already open when this was opened is on Home, not news.
        if (!news || (first && n.kind !== "briefing" && !signIn)) {
          for (const t of things) seen.add(t);
          continue;
        }
        if (now.quiet || muted) continue;
        // A background device that cannot show the briefing must leave it for another screen.
        if (n.kind === "briefing" && !allowed && !document.hasFocus()) continue;
        if (signIn && (!on || (!allowed && !document.hasFocus()))) continue;
        for (const t of things) seen.add(t);
        const several = all.length > 1 && now.workspace_id !== here;
        const title = several ? `${n.title} · ${now.workspace}` : n.title;
        const click = clickFor(now.workspace_id, n);
        const show = () => {
          if (disposed) return;
          tell(title, n, tag, allowed, showing.current, () => void openNotice(click));
        };
        if (n.kind === "briefing") {
          void engine.call("briefings.notice_shown", { id: n.key }, { workspace: now.workspace_id }).then(
            (r) => r.shown && show(),
            () => seen.delete(things[0] ?? ""),
          );
        } else if (signIn) {
          void engine.call("notices.claim", { id: n.things[0] ?? "" }, { workspace: now.workspace_id }).then(
            (r) => {
              if (!r) seen.delete(things[0] ?? "");
              else if (r.shown && prefs.get().desktopNotices) show();
            },
            () => seen.delete(things[0] ?? ""),
          );
        } else show();
      }
    }
    // A thing that is settled takes its notice with it.
    for (const [tag, note] of showing.current) {
      if (!open.has(tag)) {
        note.close();
        showing.current.delete(tag);
      }
    }
    return () => {
      disposed = true;
    };
  }, [ready, stamp, on, muted, here, engine, openNotice]); // eslint-disable-line react-hooks/exhaustive-deps
  return null;
}

function tell(
  title: string,
  n: NoticeLine,
  tag: string,
  allowed: boolean,
  showing: Map<string, Notification>,
  open: () => void,
) {
  // The engine writes a request's summary in English; a Hindi screen reads it in Hindi where it can.
  const body = n.kind === "agent_done" ? n.body : said(n.body);
  if (document.hasFocus()) {
    if (!["needs_you", "agent_done", "agent_help"].includes(n.kind))
      toast({ title, about: body, action: { label: said("Open it"), run: open } });
    return;
  }
  if (!allowed) return;
  const note = browserNotice(title, body, tag);
  if (!note) return;
  note.onclick = () => {
    window.focus();
    if (showing.get(tag) === note) {
      showing.delete(tag);
      if (canNotify()) open();
    }
    note.close();
  };
  showing.get(tag)?.close();
  showing.set(tag, note);
}
