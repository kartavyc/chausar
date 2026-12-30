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
import { useEngine, useHas, useOp, useStatus, useWorkspace } from "@/engine";
import { language, t } from "@/i18n";
import { said } from "@/i18n/said";
import { prefs, toast, useStore } from "@/kit";
import { browserNotice, canNotify, useMuted } from "./notice-delivery";
import { browserTakeovers } from "./joined-notice-access";
import { clickFor, useOpenNotice } from "./notice-open";

const EVERY = 30_000;
type Showing = Map<string, { note: Notification; revision: string }>;
const revision = (line: NoticeLine) => JSON.stringify([line.kind, line.at, line.path, line.things]);

export function NoticesPoll() {
  const on = useStore(prefs, (p) => p.desktopNotices);
  const previews = useStore(prefs, (p) => p.noticePreviews);
  const until = useStore(prefs, (p) => p.noticesMutedUntil);
  const muted = useMuted(until);
  const shell = typeof window !== "undefined" && Boolean(window.__TAURI__);
  const online = useStatus().state === "online";
  const has = useHas("notices.list") && !shell;
  const handoffs = useHas("browser.chat_handoffs") && on;
  const engine = useEngine();
  const openNotice = useOpenNotice();
  const here = useWorkspace().id;
  const spaces = useOp("workspaces.list", {}, { enabled: has });
  const lang = language();
  const replyTitles = on && previews && !muted && canNotify();
  const request = { language: lang, ...(replyTitles ? { reply_titles: true } : {}) };
  const activeSpaces = (spaces.data ?? []).filter((w) => w.state === "active");
  const lists = useQueries({
    queries: activeSpaces.map((w) => ({
      queryKey: ["notices.list", w.id, lang, replyTitles, handoffs],
      queryFn: async ({ signal }: { signal: AbortSignal }) => {
        const options = { workspace: w.id, signal };
        const now = await engine.call("notices.list", request, options);
        const list = now.list.filter((line) => line.kind !== "takeover");
        if (handoffs && !now.quiet && now.workspace_id === w.id) {
          const extra = await browserTakeovers(engine, options).catch(() => []);
          for (const line of extra)
            list.push({
              ...line,
              title: t("A private tab needs your help"),
              body: t("Open the chat on the computer running Chausar."),
            });
        }
        return { ...now, list };
      },
      // A different preview choice may have left an old snapshot in the cache.
      staleTime: 0,
      refetchInterval: EVERY,
      refetchIntervalInBackground: on,
      enabled: has,
      meta: {
        topics: [
          "approvals",
          ...(handoffs ? ["browser_tabs", "browser_profiles"] : []),
          "briefings",
          "insights",
          "sites",
          "tasks",
          "devices",
          "agents",
          "runs",
          "messages",
          "conversations",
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
  const ready = has && online && spaces.isSuccess && lists.every((q) => !q.isPending);
  const fetching = spaces.isFetching || lists.some((q) => q.isFetching);
  // A workspace may fail its first read while others succeed. Baseline it only
  // once its own first snapshot arrives. Keep revisions through reconnects.
  const told = useRef(new Map<string, Set<string>>());
  const showing = useRef<Showing>(new Map());
  useEffect(() => {
    const open = showing.current;
    return () => {
      for (const { note } of open.values()) note.close();
      open.clear();
    };
  }, [on, previews, muted]);

  const stamp = JSON.stringify(
    all.map((n) => [n.workspace_id, n.quiet, n.list.map((l) => [l.key, revision(l)])]),
  );

  // A poll starting with unchanged data must not discard a claim already in flight.
  // Invalidate it on a changed snapshot, connection, reader or device choice.
  const generation = useRef(0);
  useEffect(
    () => () => {
      generation.current++;
    },
    [ready, stamp, on, muted, previews, here, engine, openNotice],
  );

  useEffect(() => {
    if (!ready) {
      for (const { note } of showing.current.values()) note.close();
      showing.current.clear();
      return;
    }
    if (fetching) return;
    const open = new Map<string, string>();
    const allowed = canNotify();
    const attempt = generation.current;
    for (const now of all) {
      const first = !told.current.has(now.workspace_id);
      const seen = told.current.get(now.workspace_id) ?? new Set<string>();
      told.current.set(now.workspace_id, seen);
      for (const n of now.list) {
        const signIn = n.kind === "ai_sign_in";
        const tag = signIn ? `${n.key}:${n.things[0]}` : `${now.workspace_id}:${n.key}`;
        if (!now.quiet) open.set(tag, revision(n));
        const things = n.things;
        const news = things.some((t) => !seen.has(t));
        // Do not replay an existing backlog or build one while notices are off.
        // Foreground toasts can still help while the app is in use.
        const skip = first || (!on && (now.quiet || !document.hasFocus()));
        if (!news || (skip && n.kind !== "briefing" && !signIn)) {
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
          if (attempt !== generation.current) return;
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
    // A group can shrink to one remaining question in a different chat.
    // Retire the old click without announcing the remaining work again.
    for (const [tag, { note, revision }] of showing.current) {
      if (open.get(tag) !== revision) {
        note.close();
        showing.current.delete(tag);
      }
    }
  }, [ready, fetching, stamp, on, muted, previews, here, engine, openNotice]); // eslint-disable-line react-hooks/exhaustive-deps
  return null;
}

function tell(
  title: string,
  n: NoticeLine,
  tag: string,
  allowed: boolean,
  showing: Showing,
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
  const note = browserNotice(title, body, tag, n.kind);
  if (!note) return;
  note.onclick = () => {
    if (showing.get(tag)?.note === note) {
      window.focus();
      showing.delete(tag);
      if (canNotify()) open();
    }
    note.close();
  };
  showing.get(tag)?.note.close();
  showing.set(tag, { note, revision: revision(n) });
}
