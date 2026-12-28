import { uniqueFiles } from "./draft-recovery";
import type { NewChatArea } from "./new-draft";
import type { DraftSkill } from "./use-here";
import { useCallback, useSyncExternalStore } from "react";
import type { Choice, RequestedTool } from "@/contracts";
import { readTab, type TabRef } from "./tab-reference";
import { readTool } from "./tool-choice";
import { type StoredFile, useCurrentServer, useOp, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { store, useStore, type Store } from "@/kit";
import { readMentions, type AgentMention } from "./composer-tokens";
import { readContextMentions, type ContextMention } from "./context-mentions";
import { readChannelReceipt, type ChannelReceipt } from "./channel-send-receipt";
import { readQuotes, type CheckedQuote } from "./message-quote-range";

/** Non-serializable. Only the original window may retry with these bytes. */
export type FileTransfer = {
  source: File;
  draft: string;
  attempt: { id: string; path?: string };
  progress: Store<{ loaded: number | null }>;
  controller?: AbortController;
};

export type Attached = {
  key: string;
  name: string;
  mime: string;
  size: number;
  file: Pick<StoredFile, "id" | "sha256" | "version"> | null;
  failed?: string;
  transfer?: FileTransfer;
  preview?: File;
  local?: { draft: string; source: File; screen: boolean };
};

type Contents = {
  channelReceipt?: ChannelReceipt;
  /** Bind a conversation draft to the ordered team the writer saw. */
  team?: string[];
  /** A Home draft keeps its addressee across setting changes and restores.
   * Older drafts without an addressee belong to the built-in lead. */
  home?: { agent: string; update?: string };
  /** Only the message ID. Resolve its current text in this chat, never from storage. */
  replyTo?: string;
  quotes?: CheckedQuote[];
  text: string;
  files: Attached[];
  mentions?: AgentMention[];
  contextMentions?: ContextMention[];
  tool?: RequestedTool;
  tab?: TabRef;
  skill?: DraftSkill;
  choice?: Choice | null;
};
type Saved = Contents & { id: string; uncertain?: boolean };
type State = Contents & { saved: Saved[]; unsaved?: boolean };
export type DraftStore = Store<State> & { refresh?: () => void; forNewHomeDrafts?: (id?: string) => void };
export function hasContents(d: Contents) {
  return Boolean(
    d.text ||
    d.replyTo !== undefined ||
    d.quotes?.length ||
    d.files.length ||
    d.mentions?.length ||
    d.contextMentions?.length ||
    d.tool ||
    d.skill ||
    d.tab,
  );
}
export function needsOriginalWindow(draft: State) {
  return (
    draft.unsaved ||
    draft.channelReceipt?.review ||
    draft.saved.some((entry) => entry.uncertain) ||
    [draft, ...draft.saved].some(({ files }) =>
      files.some((f) => f.local || f.transfer || (!f.file && !f.failed)),
    )
  );
}
const empty = (): Contents => ({ text: "", files: [] });
const prefix = "chausar.chat-draft.v1.";
const sessions = new Map<string, DraftStore>();

/** Saved text and uploaded files survive a restart. An unacknowledged send
 * or local attachment needs a decision in its original chat first. */
export function hasVolatileDraft() {
  for (const store of sessions.values()) {
    if (needsOriginalWindow(store.get())) return true;
  }
  return false;
}

// Store only uploaded references. An incomplete upload must never silently
// disappear on reload. A desktop screen selection stays in memory exclusively.
function encode({
  text,
  files,
  mentions,
  contextMentions,
  choice,
  skill,
  tool,
  tab,
  replyTo,
  quotes,
  home,
  team,
}: Contents) {
  return {
    home,
    team,
    text,
    mentions,
    contextMentions: readContextMentions(contextMentions),
    replyTo,
    quotes: readQuotes(quotes),
    choice,
    skill,
    tab: readTab(tab),
    tool: readTool(tool),
    files: files.map(({ key, name, size, mime, file, local }) => ({
      key,
      name: local ? t("Local attachment") : name,
      size: local ? 0 : size,
      mime: local ? "" : mime,
      file: file ? { id: file.id, version: file.version, sha256: file.sha256 } : null,
    })),
  };
}

function read(key: string): State {
  const blank = { ...empty(), saved: [] };
  try {
    const raw = localStorage.getItem(prefix + key);
    if (!raw) {
      const legacy = JSON.parse(localStorage.getItem("chausar.drafts") ?? "{}")?.[key];
      return typeof legacy === "string" ? { ...blank, text: legacy } : blank;
    }
    const decode = ({
      text,
      files,
      mentions,
      contextMentions,
      choice,
      skill,
      tool,
      tab,
      replyTo,
      quotes,
      home,
      team,
      channelReceipt,
    }: Contents): Contents => {
      if (typeof text !== "string" || !Array.isArray(files)) throw new TypeError();
      return {
        text,
        channelReceipt: readChannelReceipt(channelReceipt),
        mentions: readMentions(mentions),
        contextMentions: readContextMentions(contextMentions),
        quotes: readQuotes(quotes),
        team:
          team === undefined
            ? undefined
            : Array.isArray(team) && team.every((a) => typeof a === "string")
              ? team
              : [],
        home:
          home === undefined
            ? undefined
            : {
                agent: typeof home?.agent === "string" ? home.agent : "",
                update: home?.update === undefined || typeof home?.update === "string" ? home?.update : "",
              },
        // Malformed references must remain blocked until explicitly removed.
        replyTo:
          replyTo === undefined
            ? undefined
            : typeof replyTo === "string" && /^[a-zA-Z0-9_-]{1,128}$/.test(replyTo)
              ? replyTo
              : "",
        tab: readTab(tab),
        tool: readTool(tool),
        skill:
          skill === undefined
            ? undefined
            : skill &&
                [skill.id, skill.agent, skill.name, skill.revision].every(
                  (x) => typeof x === "string" && x.length > 0,
                )
              ? { id: skill.id, agent: skill.agent, revision: skill.revision, name: skill.name }
              : { id: "", agent: "", name: "", revision: "" },
        choice:
          choice &&
          typeof choice.provider_id === "string" &&
          (choice.model == null || typeof choice.model === "string") &&
          (choice.effort == null || ["minimal", "low", "medium", "high", "max"].includes(choice.effort))
            ? { provider_id: choice.provider_id, model: choice.model, effort: choice.effort }
            : null,
        files: uniqueFiles(
          files.map(({ key, name, size, mime, file }) => {
            if (
              typeof key !== "string" ||
              typeof name !== "string" ||
              typeof mime !== "string" ||
              typeof size !== "number"
            )
              throw new TypeError();
            if (
              file &&
              typeof file.id === "string" &&
              typeof file.sha256 === "string" &&
              typeof file.version === "number"
            )
              return { key, name, size, mime, file };
            return { key, name, size, mime, file: null, failed: t("Attach again") };
          }),
        ),
      };
    };
    const data: State = JSON.parse(raw);
    return {
      ...decode(data),
      saved: data.saved.map((entry) => {
        if (typeof entry.id !== "string") throw new TypeError();
        return { ...decode(entry), id: entry.id, uncertain: entry.uncertain === true };
      }),
    };
  } catch {
    return { ...blank, unsaved: true };
  }
}

// Conversation lists should never mount permanent draft stores for every unopened chat.
// Announce only the presence of local work, never its words, attachments or author.
const changes = new EventTarget();
function active(draft: State) {
  return !!draft.saved.length || hasContents({ ...draft, text: draft.text.trim() });
}

// Count stored drafts, including those set aside. Never expose text or create live
// stores for unopened chats. Scope each key exactly as the composer does.
export function draftCount(keyFor: (area: string) => string) {
  const keys = new Set<string>();
  for (let i = 0; i < localStorage.length; i++) {
    const key = localStorage.key(i);
    if (key?.startsWith(prefix)) keys.add(key.slice(prefix.length));
  }
  for (const key of Object.keys(JSON.parse(localStorage.getItem("chausar.drafts") ?? "{}"))) keys.add(key);
  let count = 0;
  for (const key of keys) {
    let parts;
    try {
      parts = JSON.parse(key);
    } catch {
      continue;
    }
    if (!Array.isArray(parts) || typeof parts[2] !== "string" || keyFor(parts[2]) !== key) continue;
    const draft = read(key);
    if (draft.unsaved) return null;
    count += draft.saved.length;
    if (hasContents({ ...draft, text: draft.text.trim() })) count++;
  }
  return count;
}

export function useHasDraft(key: string) {
  const listen = useCallback(
    (changed: () => void) => {
      const otherWindow = (e: StorageEvent) => {
        if (!e.key || e.key === prefix + key) changed();
      };
      changes.addEventListener(key, changed);
      window.addEventListener("storage", otherWindow);
      return () => {
        changes.removeEventListener(key, changed);
        window.removeEventListener("storage", otherWindow);
      };
    },
    [key],
  );
  return useSyncExternalStore(listen, () => active(sessions.get(key)?.get() ?? read(key)));
}

export function draftStore(key: string | null): DraftStore {
  if (!key) return store<State>(null, { ...empty(), saved: [] });
  const seen = sessions.get(key);
  if (seen) return seen;
  const memory = store<State>(null, read(key));
  let homeDefault: string | undefined;
  const session: DraftStore = {
    ...memory,
    forNewHomeDrafts(id) {
      homeDefault = id;
    },
    refresh() {
      const local = memory.get();
      if (needsOriginalWindow(local)) return;
      const next = read(key);
      memory.set(next);
      if (active(local) !== active(next)) changes.dispatchEvent(new Event(key));
    },
    set(change) {
      const current = memory.get();
      let next = typeof change === "function" ? change(current) : change;
      if (next === current) return;
      if (next.team && !hasContents(next)) next = { ...next, team: undefined };
      if (next.home && !hasContents(next)) next = { ...next, home: undefined };
      if (current.channelReceipt?.review && next.channelReceipt === current.channelReceipt) {
        // Team refreshes must keep the roster used by the original request.
        next = { ...next, team: current.team };
        if (JSON.stringify(encode(next)) !== JSON.stringify(encode(current))) {
          const { saved: _saved, unsaved: _unsaved, ...original } = current;
          next = {
            ...next,
            channelReceipt: undefined,
            saved: [{ ...original, id: crypto.randomUUID(), uncertain: true }, ...next.saved],
          };
        }
      }
      // Set the destination on the first edit only, never on restoring an old
      // draft or receiving another window's storage event.
      if (
        homeDefault &&
        !next.home &&
        !hasContents(current) &&
        hasContents(next) &&
        next.saved.length >= current.saved.length
      )
        next = { ...next, home: { agent: homeDefault } };
      let unsaved = false;
      try {
        // Each conversation gets a separate key, so edits in other windows
        // never replace a workspace's complete set of drafts.
        const old = localStorage.getItem("chausar.drafts");
        const legacy = JSON.parse(old ?? "{}");
        const hasOld = Object.hasOwn(legacy, key);
        if (!hasContents(next) && !next.saved.length && !next.choice && !hasOld) {
          localStorage.removeItem(prefix + key);
        } else {
          localStorage.setItem(
            prefix + key,
            JSON.stringify({
              ...encode(next),
              channelReceipt: next.channelReceipt,
              saved: next.saved.map((draft) => ({
                ...encode(draft),
                channelReceipt: draft.channelReceipt,
                id: draft.id,
                uncertain: draft.uncertain,
              })),
            }),
          );
        }
        if (hasOld || !old) {
          delete legacy[key];
          localStorage.setItem("chausar.drafts", JSON.stringify(legacy));
        }
      } catch {
        unsaved = true;
      }
      memory.set({ ...next, unsaved });
      if (active(current) !== active(next)) changes.dispatchEvent(new Event(key));
    },
  };
  window.addEventListener("storage", (e) => {
    if (e.key !== prefix + key && e.key !== null) return;
    const local = memory.get();
    if (local.unsaved) return;
    const next = read(key);
    // Text written in another window must not drop this window's local
    // files, or turn a local upload that is still running into a stale one.
    next.files = next.files.map((f) =>
      !f.file ? (local.files.find((l) => l.key === f.key && (!l.failed || l.transfer)) ?? f) : f,
    );
    memory.set(next);
    if (active(local) !== active(next)) changes.dispatchEvent(new Event(key));
  });
  sessions.set(key, session);
  return session;
}

const legacyMembers = new WeakMap<object, string>();
export function useDraftKeys() {
  const server = useCurrentServer();
  const ws = useWorkspace();
  const me = useOp("people.me", {}).data;
  if (me?.role === "owner") return (area: string) => JSON.stringify([server.id, ws.id, area]);
  if (!me?.device_id && !legacyMembers.has(server)) legacyMembers.set(server, crypto.randomUUID());
  return (area: string) =>
    JSON.stringify([server.id, ws.id, area, me?.device_id ?? legacyMembers.get(server)]);
}

export function useDraftKey(area: string) {
  return useDraftKeys()(area);
}

export function useDraftText(area: "home" | NewChatArea | "plan") {
  return useStore(draftStore(useDraftKey(area)), (d) => d.text);
}

export function useSetDraft(area: "home" | "new" | "plan") {
  const source = draftStore(useDraftKey(area));
  return useCallback((text: string) => source.set((d) => ({ ...d, text })), [source]);
}

export function quotedDraft(now: string, words: string) {
  // The engine reads @ after punctuation (including / and another @) as a request
  // for a teammate. Keep ordinary addresses such as hello@example.com intact.
  const quoted = words
    .replace(/([\p{L}\p{N}])?@/gu, (match, before: string = "") =>
      /[\p{L}\p{N}]$/u.test(before.toLowerCase()) ? match : before + "＠",
    )
    .replace(/\r\n?/g, "\n")
    .replace(/^/gm, "> ");
  return (now ? now + "\n\n" : "") + quoted + "\n\n";
}

/** Keep the outgoing draft until the engine acknowledges it. Never resend from storage. */
export function park(source: DraftStore, uncertain = false) {
  const id = crypto.randomUUID();
  source.set(({ saved, unsaved: _unsaved, ...contents }) => ({
    ...empty(),
    saved: [{ ...contents, id, uncertain: uncertain || contents.channelReceipt?.review }, ...saved],
  }));
  return id;
}

export function removeSaved(source: DraftStore, id: string) {
  source.set((d) => ({ ...d, saved: d.saved.filter((s) => s.id !== id) }));
}

export function restore(source: DraftStore, id: string, action?: "open" | "rejected") {
  source.set((d) => {
    const { saved: entries, unsaved: _unsaved, ...contents } = d;
    const entry = entries.find((s) => s.id === id);
    if (!entry) return d;
    const saved = entries.filter((s) => s.id !== id);
    if (hasContents(contents))
      saved.unshift({ ...contents, id: crypto.randomUUID(), uncertain: contents.channelReceipt?.review });
    const { id: _id, uncertain: _uncertain, ...restored } = entry;
    const channelReceipt = restored.channelReceipt;
    return {
      ...restored,
      channelReceipt:
        action === "open" && entry.uncertain && channelReceipt
          ? { ...channelReceipt, review: true }
          : action === "rejected" && !channelReceipt?.review
            ? undefined
            : channelReceipt,
      saved,
    };
  });
}
