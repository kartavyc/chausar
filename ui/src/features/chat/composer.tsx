/** Where the person writes. Used in every conversation and on Home. */
import { sendKey } from "./composer-keys";
import { focusList } from "./shortcuts";
import { useQueryClient } from "@tanstack/react-query";
import { ArrowUp, ChevronDown, Paperclip, UsersRound, Square as StopIcon, X } from "lucide-react";
import {
  type ClipboardEvent,
  type KeyboardEvent,
  type ReactNode,
  type Ref,
  useId,
  useImperativeHandle,
  useLayoutEffect,
  useRef,
  useState,
} from "react";
import {
  type Agent,
  type StoredFile,
  type SendMode,
  type Message,
  asError,
  useCall,
  useEvents,
  useHas,
  useOp,
  useWorkspace,
} from "@/engine";
import { t } from "@/i18n";
import { agentName } from "@/features/agents/names";
import { usePeople } from "@/features/agents/use-agents";
import {
  Button,
  cx,
  IconButton,
  Keys,
  Menu,
  Spinner,
  Tip,
  isMac,
  prefs,
  toast,
  toastError,
  useStore,
} from "@/kit";
import { comboOf } from "@/kit/keys";
import { useNarrow } from "@/shell/layout";
import { canMentionInSide, reviewTabMention, type TabRef } from "./tab-reference";
import { useSuggest } from "./suggest";
import { textOf } from "./parts";
import { VoiceButtons, VoiceLine, useVoice } from "./talk";
import { NextQuestion } from "./next-question";
import { useLatest } from "./voice";
import { VoiceMode } from "./voice-mode";
import { createComposerMore } from "./composer-more";
import { ComposerTools } from "./composer-tools";
import { useCan, useConversationAccess, useOwner } from "@/shell/role";
import type { Choice, Conversation, MessageSend } from "@/contracts";
import { Audience } from "./audience";
import { ChatModel } from "./chat-model";
import { AskScreen } from "./ask-screen";
import { ElementPreview, quoteElement } from "./element-picker";
import { ChatMeeting } from "./meetings";
import { ChatConnections } from "./connect";
import { chatMatchesRecipient } from "./connection-review";
import { sideNotice, useSideQuestion } from "./side-question";
import { MemberMemory } from "./channel-memory";
import { isMemberChat } from "./member-memory";
import { isMessageSide } from "./message-side";

import { AttachmentTray, useAttachments } from "./attachments";
import { draftStore, hasContents, useDraftKey, park, quotedDraft, removeSaved, restore } from "./drafts";
import { recoverRejected } from "./draft-recovery";
import { DraftTools } from "./draft-tools";
import type { Selection } from "@/features/computer/start";
import { ChatComputer } from "@/features/computer/chat";
import { BrowserBeside } from "@/features/browser/beside";
import { reviewAgentMentions } from "./mention-review";
import { contextNote, reviewContextMentions } from "./context-mentions";
import { requestedSelections } from "./composer-tokens";
import { channelRecoveryError, type DraftAttempt } from "./channel-send-receipt";
import { DraftQuoteList, useCheckedQuotes } from "./message-quotes";
import { type CheckedQuote, maxQuotes, quoteKey, quoteTextFits, withoutPassage } from "./message-quote-range";
import type { QuoteTarget } from "./quote-context";
export { useDraftText, useSetDraft } from "./drafts";
export type Draft = {
  computer?: Selection;
  text: string;
  files: string[];
  expect_files?: MessageSend["expect_files"];
  browser_tab?: string;
  browserExcerpt?: { tab: TabRef; signal?: AbortSignal };
  skills?: string[];
  expect_skills?: string[];
  requested_tool?: MessageSend["requested_tool"];
  mode?: SendMode;
  to: string[];
  /** The given IDs came from selected agents in the composer. */
  explicitTo?: boolean;
  reply_to?: string;
  quotes?: CheckedQuote[];
  choice?: Choice;
  returnTo?: { parent: string; agent: string };
  /** Said during a live voice call. */
  spoken?: boolean;
};
export type ComposerHandle = {
  continuation: () => void;
  quote: (words: string | CheckedQuote, target?: QuoteTarget) => void | boolean;
  replyTo: (id: string) => void;
  focus: () => void;
  add: (files: Iterable<File>) => void;
  drop: (path: string) => void;
  /** Open the file chooser. */
  pick: () => void;
  /** Attach a file already in the workspace's files. */
  attach: (file: StoredFile) => void;
};

export function Composer({
  draftKey: draftArea,
  onModeBusy,
  placeholder,
  team,
  working,
  steers = true,
  onSend,
  onRoute,
  onStop,
  stopping,
  recent,
  homeSource,
  under,
  autoFocus,
  conversationId,
  messages,
  conversation,
  recipients,
  checkingRecipient,
  ref,
}: {
  draftKey: string;
  onModeBusy?: (busy: boolean) => void;
  /** Set in a conversation: there one can talk it through, with answers read aloud. */
  conversationId?: string;
  messages?: Message[];
  conversation?: Conversation;
  recipients?: Agent[];
  checkingRecipient?: boolean;
  placeholder: string;
  /** Who can be mentioned. */
  team: Agent[];
  /** A turn is running and may accept new words. */
  working?: boolean;
  /** The agent takes new words into the work in progress when nothing else is chosen. */
  steers?: boolean;
  /** Resolves once the engine has it. If it fails the words stay. */
  onSend: (d: Draft, attempt: DraftAttempt) => Promise<unknown>;
  onRoute?: (d: Draft) => Promise<boolean>;
  onStop?: () => void;
  stopping?: boolean;
  /** Latest receipt, or what to do after an interruption. */
  recent?: ReactNode;
  homeSource?: ReactNode;
  /** Quiet controls under the text: the model, how full the context is. */
  under?: ReactNode;
  autoFocus?: boolean;
  ref?: Ref<ComposerHandle>;
}) {
  const call = useCall();
  const queries = useQueryClient();
  const draftKey = useDraftKey(draftArea);
  const areaKey = draftArea.startsWith("new:") ? "new" : draftArea;
  const privateSide = isMessageSide(conversation) || isMemberChat(conversation);
  const sideStatusId = useId();
  // A screen question opens its own draft. Never merge it with an existing draft,
  // or copy the question to shared storage before the owner decides to send.
  const trayScreen = areaKey === "new" && !!window.__CHAUSAR_TRAY_SCREEN__;
  const [scratch] = useState(() =>
    privateSide || (areaKey === "new" && window.__CHAUSAR_SCREEN__) || trayScreen ? draftStore(null) : null,
  );
  const draftSource = scratch ?? draftStore(draftKey);
  const draft = useStore(draftSource);
  const recovering = draft.channelReceipt?.review === true;
  const { text: savedText, choice, replyTo, mentions: selectedMentions, contextMentions } = draft;
  const hasReferences = !!contextMentions?.length;
  const quotes = draft.quotes ?? [];
  const quoting = quotes.length > 0;
  const quoteSupported = useCheckedQuotes();
  const [staleQuotes, setStaleQuotes] = useState<{ key: string; passages: ReadonlySet<string> }>();
  const mentioned = selectedMentions?.map((a) => a.id) ?? [];
  const roster = conversation?.agent_ids;
  useLayoutEffect(() => {
    if (roster && !draft.team && !recovering && hasContents(draft))
      draftSource.set((d) => (d === draft ? { ...d, team: roster } : d));
  }, [draft, draftSource, recovering, roster]);
  const teamChanged = !!roster && !!draft.team && JSON.stringify(draft.team) !== JSON.stringify(roster);
  // Intercept /btw before the first keystroke of the question reaches the persistent
  // draft. Even an edit to the prefix stays temporary until the box is cleared.
  const [temporary, setTemporary] = useState<{ key: string; text: string }>();
  const sideText = temporary?.key === draftKey ? temporary.text : undefined;
  const text = sideText ?? savedText;
  const isSide = (v: string) => !privateSide && /^\s*\/btw(?:\s|$)/i.test(v);
  const side = sideText !== undefined || isSide(text);
  const compact = !side && text.trim() === "/compact";
  const can = useCan();
  const access = useConversationAccess(conversation);
  const supportsNow = useHas("conversations.compact_now");
  const supportsQueue = useHas("conversations.compact");
  const mayCompactNow = supportsNow && can("conversations.compact_now");
  const mayQueue = supportsQueue && can("conversations.compact");
  const compactHint = useId();
  const compactAvailable =
    !!conversationId &&
    conversation?.id === conversationId &&
    conversation.kind === "direct" &&
    conversation.state === "open" &&
    conversation.agent_ids.length === 1 &&
    !conversation.channel_id &&
    !conversation.routine_run_id &&
    access("chat") &&
    can("conversations.context") &&
    (mayCompactNow || mayQueue);
  useEvents((event) => {
    if (
      !compactAvailable ||
      event.topic !== "conversations" ||
      event.kind !== "context_compaction_finished" ||
      event.entity_id !== conversationId
    )
      return;
    const result = event.data as { done?: boolean; failed?: boolean; no_history?: boolean } | null;
    if (result?.done) toast(t("History shortened. Your messages stay here."));
    else if (result?.failed)
      toast(
        result.no_history ? t("There is no more history to shorten.") : t("Could not shorten this chat."),
      );
  });
  const aside = useSideQuestion(privateSide ? undefined : conversation, team);
  if (temporary && temporary.key !== draftKey) setTemporary(undefined);
  const workspace = useWorkspace();
  const mayRead = can("messages.get");
  const replying = replyTo !== undefined;
  const original = useOp(
    "messages.get",
    { id: replyTo ?? "" },
    {
      enabled: !!replyTo && !!conversationId && mayRead,
      topics: ["messages"],
    },
  );
  const reply =
    mayRead &&
    !original.error &&
    original.data &&
    original.data.id === replyTo &&
    original.data.workspace_id === workspace.id &&
    original.data.conversation_id === conversationId
      ? original.data
      : undefined;
  const clearReply = () => draftSource.set((d) => ({ ...d, replyTo: undefined }));
  const tray = useAttachments(draftSource, draftKey, !!scratch, !privateSide);
  const { files, add, attach, attachments, ready, uploading, failed, hasLocal, allowed } = tray;
  const filesBlocked = !allowed && files.length > 0;
  const owner = useOwner();
  // Native text stays with this composer in this window until Send.
  const [pickedElement, setPickedElement] = useState<{ key: string; lines: string[] }>();
  const element = owner && pickedElement?.key === draftKey ? pickedElement : undefined;
  if (pickedElement && pickedElement.key !== draftKey) setPickedElement(undefined);
  const setText = (value: string) => {
    if (isSide(value) || (side && value && !/^\s*\/(b(t)?)?$/i.test(value))) {
      setTemporary({ key: draftKey, text: value });
      if (sideText === undefined && savedText && draftSource.get().text === savedText)
        draftSource.set((d) => ({ ...d, text: "" }));
      return;
    }
    setTemporary(undefined);
    // Another window may have prepared a new ordinary draft while this question was open.
    if (!value && sideText !== undefined) return;
    draftSource.set((d) => ({ ...d, text: value }));
  };
  const [sending, setSending] = useState(false);
  const [unconfirmed, setUnconfirmed] = useState<string>();
  const [talking, setTalking] = useState(false);
  const removed =
    reply?.sender.kind === "agent" &&
    conversation?.kind === "group" &&
    !conversation.agent_ids.includes(reply.sender.agent_id);
  const replyBlocked = teamChanged || (replying && (!reply || side || removed));
  const [chosen, setMode] = useState<"steer" | "queue">();
  const delivery = useHas("messages.delivery_default");
  const preference = useOp(
    "messages.delivery_default",
    {},
    {
      enabled: !!working && delivery && steers && can("messages.delivery_default"),
      topics: ["settings"],
    },
  );
  const join = steers && (!delivery || (!preference.error && preference.data?.join));
  const mode = chosen ?? (join ? "steer" : "queue");
  const area = useRef<HTMLTextAreaElement>(null);
  const pick = useRef<HTMLInputElement>(null);
  const desktop = window.__CHAUSAR__?.platform === "desktop";
  const narrow = useNarrow() && !desktop;
  const iconClass = desktop ? "size-9! rounded-full! touch:size-10! [&>svg]:size-4.5" : undefined;
  const [actions] = useState(createComposerMore);
  const more = desktop && !side && !privateSide ? actions : undefined;
  const groupId = useId();
  const group = desktop && conversation?.kind === "group" && team.length > 0;
  // Chat can arrive after the header. Preserve any focus the person has
  // already moved, including a keyboard shortcut, menu or search field.
  const focusOnMount = useRef({
    requested: Boolean(autoFocus && !narrow),
    sideOf: conversation?.kind === "side" ? conversation.parent_id : null,
  });
  useLayoutEffect(() => {
    const request = focusOnMount.current;
    if (!request.requested) return;
    request.requested = false;
    // Existing saved side chats can pass focus from their original launcher.
    // Leave other buttons and any active input alone.
    const here = document.activeElement;
    if (
      here === document.body ||
      (request.sideOf && here?.getAttribute("data-conversation-menu") === request.sideOf)
    )
      area.current?.focus({ preventScroll: true });
  }, []);
  // On a phone Enter is a new line, whatever the setting: there is a button to send.
  const enterSends = useStore(prefs, (p) => p.enterSends) && !narrow;
  const editor = useLatest({ draftKey, side });
  const voice = useVoice({
    draftKey,
    chat: true,
    add: (said) => {
      const append = (now: string) => now + (now && !/\s$/.test(now) ? " " : "") + said;
      // A /btw question typed while dictating must stay in this window.
      const current = editor.current.draftKey === draftKey;
      if (current && editor.current.side) {
        setTemporary((prior) => (prior?.key === draftKey ? { ...prior, text: append(prior.text) } : prior));
      } else if (current) {
        setText(append(draftSource.get().text));
      } else {
        // Late words still belong to the original store. Leave the new editor alone.
        draftSource.set((d) => {
          const words = append(d.text);
          return isSide(words) ? d : { ...d, text: words };
        });
      }
      if (current && area.current?.closest("[data-screen-composer]")?.contains(document.activeElement))
        area.current.focus();
    },
  });
  const dictating = voice.stage !== "off";
  // A skill or tool binds to the one reviewed agent for this chat.
  const targets =
    conversation && conversation.kind !== "group" && conversation.agent_ids.length === 1
      ? team
      : areaKey === "home"
        ? (recipients ?? team.filter((a) => a.lead))
        : (areaKey === "new" || areaKey.startsWith("dock-")) && !scratch
          ? recipients
          : undefined;
  const target = targets?.length === 1 ? targets[0] : undefined;
  const privateSideBusy = privateSide && !!conversation?.active.length;
  const privateSideUnavailable = privateSide && (target?.hidden || target?.state !== "active");
  const sideStatus = privateSideBusy
    ? t("Wait for the current reply before sending. You can keep writing here.")
    : privateSideUnavailable
      ? target?.state === "paused" && !target.hidden
        ? t("This agent is paused.")
        : t("This agent is unavailable.")
      : undefined;
  const description = compact ? compactHint : sideStatus ? sideStatusId : group ? groupId : undefined;
  const to = privateSide
    ? []
    : mentioned.length
      ? mentioned
      : team.filter((a) => mentions(text, a.name)).map((a) => a.id);
  const connectRecipient =
    target?.state === "active" &&
    !target.hidden &&
    to.every((id) => id === target.id) &&
    (!conversation || chatMatchesRecipient(conversation, target))
      ? { agent: target, chat: conversation }
      : undefined;
  const editQuote = (value: CheckedQuote, previous?: CheckedQuote, reselected = false) => {
    if (privateSide || !conversationId || !quoteSupported || !mayRead || sending || recovering || side)
      return false;
    const current = draftSource.get();
    const passages = current.quotes ?? [];
    const index = previous ? passages.findIndex((q) => quoteKey(q) === quoteKey(previous)) : passages.length;
    const existing = passages[index];
    if (previous && !existing) return false;
    if (passages.some((q, i) => i !== index && quoteKey(q) === quoteKey(value))) {
      toastError({ message: t("That passage is already in the draft.") });
      return false;
    }
    if (!previous && passages.length >= maxQuotes) {
      toastError({ message: t("Quote up to 10 passages in one message.") });
      return false;
    }
    const next = [...passages];
    next[index] = reselected && existing ? { ...value, comment: existing.comment } : value;
    draftSource.set({ ...current, replyTo: undefined, quotes: next });
    if (reselected) {
      setStaleQuotes((state) => {
        if (state?.key !== draftKey) return state;
        const keys = new Set(state.passages);
        keys.delete(quoteKey(value));
        return { key: draftKey, passages: keys };
      });
    }
    return true;
  };
  const quote = (words: string | CheckedQuote, target?: QuoteTarget) => {
    // The passage picker owns its closing focus. A later focus on the message box can interrupt a comment.
    if (typeof words !== "string") return editQuote(words);
    const replyId = target?.replyTo;
    if (replyId !== undefined) {
      if (
        privateSide ||
        !conversationId ||
        !mayRead ||
        sending ||
        recovering ||
        side ||
        !/^[a-zA-Z0-9_-]{1,128}$/.test(replyId)
      )
        return false;
      if (draftSource.get().quotes?.length) {
        toastError({ message: t("Remove the quoted passages before choosing another reply.") });
        return false;
      }
      draftSource.set((d) => ({ ...d, replyTo: replyId, text: quotedDraft(d.text, words) }));
    } else {
      draftSource.set((d) => ({ ...d, text: quotedDraft(d.text, words) }));
    }
    requestAnimationFrame(() => area.current?.focus());
    return true;
  };
  const direct = !conversation || conversation.kind === "direct";
  const parentId = conversation?.kind === "side" && !privateSide ? conversation.parent_id : undefined;
  const tabParent = useOp(
    "conversations.get",
    { id: parentId ?? "" },
    { enabled: !!owner && !!parentId, topics: ["agents", "devices", "workspaces"] },
  );
  const sideTabs =
    !!conversation &&
    conversation.id === conversationId &&
    !!target &&
    !tabParent.error &&
    canMentionInSide(conversation, tabParent.data, workspace.id, target.id);
  const suggest = useSuggest(
    side || compact ? "" : text,
    setText,
    area,
    team,
    aside.enabled,
    draftSource,
    target,
    privateSide || side || sending || to.some((id) => id !== target?.id),
    {
      attach,
      quote,
      disabled: privateSide || side || sending || !!voice.mode || recovering,
      compact:
        compactAvailable &&
        !replying &&
        !quoting &&
        !files.length &&
        !mentioned.length &&
        !hasReferences &&
        !element &&
        !talking,
      tabs: !scratch && (areaKey === "new" || !!conversationId) && (direct || sideTabs),
      direct,
      references:
        !scratch &&
        (!!conversationId || areaKey === "home" || areaKey === "new" || areaKey.startsWith("dock-")),
      chat: conversationId,
      connectRecipient,
    },
  );

  useImperativeHandle(ref, () => ({
    continuation: () => {
      const words = t(
        "Continue from where you stopped. Check what was already done and avoid repeating any actions.",
      );
      const current = draftSource.get().text;
      if (!current.endsWith(words)) setText([current, words].filter(Boolean).join("\n\n"));
      area.current?.focus();
    },
    quote,
    replyTo: (id) => {
      if (draftSource.get().quotes?.length) {
        toastError({ message: t("Remove the quoted passages before choosing another reply.") });
        return;
      }
      draftSource.set((d) => ({ ...d, replyTo: id }));
      area.current?.focus();
    },
    focus: () => area.current?.focus(),
    add,
    drop: tray.drop,
    pick: () => pick.current?.click(),
    attach,
  }));
  useLayoutEffect(() => {
    const el = area.current;
    if (!el) return;
    const fit = () => {
      el.style.height = "auto";
      el.style.height = `${Math.min(el.scrollHeight, 260)}px`;
    };
    fit();
    // A panel, window resize or language change can reflow an unchanged draft.
    let width = el.clientWidth;
    const observer = new ResizeObserver(() => {
      if (el.clientWidth === width) return;
      width = el.clientWidth;
      fit();
    });
    observer.observe(el);
    return () => observer.disconnect();
  }, [text, placeholder, recovering]);

  function attachSelection(image: File, question: string) {
    if (!add([image], true)) return;
    if (question) setText([draftSource.get().text, question].filter(Boolean).join("\n\n"));
    area.current?.focus();
  }
  const { mine } = usePeople();
  const otherRequest =
    !privateSide &&
    conversation?.active.some((r) => r.state === "working" && r.requested_by && !mine(r.requested_by));
  const tab = suggest.tabs.chosen;
  const request = requestedSelections(target?.id, to, suggest.pin, suggest.tool);
  const quoteTooLong =
    quoting && !quoteTextFits(hasReferences ? `${text}\n\n${contextNote(contextMentions)}` : text, quotes);
  const quoteConflict = quoting && (!!tab || !!element || !!suggest.pin || !!suggest.tool);
  const compactError = !compact
    ? undefined
    : !compactAvailable
      ? t("Use /compact in an open one-to-one AI chat where you can shorten history.")
      : replying ||
          quoting ||
          files.length ||
          mentioned.length ||
          hasReferences ||
          element ||
          tab ||
          suggest.pin ||
          suggest.tool ||
          recovering ||
          talking ||
          voice.mode
        ? t("Use /compact on its own. Remove replies, quotes, attachments, mentions and tools first.")
        : undefined;
  const selectionBlocked =
    !!compactError ||
    suggest.blocked ||
    filesBlocked ||
    (quoting && (!quoteSupported || !mayRead || quoteTooLong || quoteConflict));
  const blocked = selectionBlocked || !request;
  const canSteer =
    !compact &&
    !privateSide &&
    !tab &&
    !element &&
    working &&
    !files.length &&
    !quoting &&
    !side &&
    !otherRequest &&
    !suggest.pin &&
    !suggest.tool;
  const save =
    !side &&
    !scratch &&
    !uploading &&
    !sending &&
    !hasLocal &&
    !dictating &&
    !element &&
    hasContents({ ...draft, text: text.trim() })
      ? () => {
          park(draftSource);
          area.current?.focus();
        }
      : undefined;
  const empty =
    !text.trim() && !ready.length && !element && !quoting && !tab?.elements?.some((element) => element.share);
  const sideBlocked =
    side &&
    (!aside.enabled ||
      files.length > 0 ||
      mentioned.length > 0 ||
      hasReferences ||
      !!suggest.pin ||
      !!suggest.tool ||
      !!tab ||
      quoting ||
      !!element);
  const waiting =
    dictating ||
    (!side && checkingRecipient) ||
    privateSideBusy ||
    privateSideUnavailable ||
    (privateSide && conversation?.state !== "open");
  const hasSideWork = useHas("messages.start_side_work");
  const returnParent = conversation?.parent_id;
  const returnAgent = conversation?.agent_ids[0];
  const returnTo =
    owner &&
    !privateSide &&
    hasSideWork &&
    conversation?.kind === "side" &&
    conversation.state === "open" &&
    returnParent &&
    returnAgent &&
    conversation.agent_ids.length === 1 &&
    !conversation.active.length &&
    !conversation.queued &&
    !side &&
    !replying &&
    !quoting &&
    !mentioned.length &&
    !files.length &&
    !element &&
    !tab &&
    !suggest.pin &&
    !suggest.tool &&
    !voice.mode &&
    !talking
      ? { parent: returnParent, agent: returnAgent }
      : undefined;
  const send = async (
    other = false,
    computer?: { selection: Selection; id: string },
    withResult = false,
    route = false,
  ) => {
    if (
      waiting ||
      draftSource.get() !== draft ||
      (computer &&
        (quoting || tab || element || mentioned.length || hasReferences || suggest.pin || suggest.tool)) ||
      (route && (quoting || element || mentioned.length || hasReferences || suggest.pin || suggest.tool)) ||
      replyBlocked ||
      empty ||
      selectionBlocked ||
      !request ||
      suggest.composing ||
      failed ||
      uploading ||
      sending ||
      (withResult && (!returnTo || hasReferences)) ||
      sideBlocked
    )
      return;
    // The server rechecks automatic delivery when it receives the message. A visible
    // wait choice must never turn into an immediate correction during a settings change.
    const now = other
      ? mode === "steer"
        ? "queue"
        : "steer"
      : (chosen ?? (mode === "queue" ? "queue" : "auto"));
    if (side) {
      aside.open(isSide(text) ? text.trim().slice(4).trim() : text.trim(), area.current);
      setText("");
      return;
    }
    setSending(true);
    if (compact) {
      // Keep commands out of the transcript and leave the existing delivery queue alone.
      try {
        if (!conversationId || computer || route || withResult) return;
        const input = { id: conversationId };
        const context = await call("conversations.context", input);
        if (context.summary_paused) {
          toast(t("A reply reached its limit. Review the work before shortening this chat."));
          return;
        }
        if (context.can_compact_now && mayCompactNow) {
          await call("conversations.compact_now", { ...input, idle_revision: context.idle_revision });
          toast(t("History shortened. Your messages stay here."));
        } else if (mayQueue) {
          const command = { ...input, when_idle: true, idle_revision: context.idle_revision };
          const result = await call("conversations.compact", command);
          toast(
            result.queued
              ? t("Request queued. Your messages stay here.")
              : t("There is no more history to shorten."),
          );
        } else {
          toast(
            context.agents.some((a) => a.compact_next)
              ? t("Waiting for chat history to be shortened.")
              : t("There is no more history to shorten."),
          );
        }
        if (draftSource.get() === draft) setText("");
      } catch (error) {
        toastError(asError(error));
      } finally {
        setSending(false);
      }
      return;
    }
    const signal = tab && suggest.tabs.signal();
    const outgoing = park(draftSource, true);
    const dropSentElement = () => setPickedElement((current) => (current === element ? undefined : current));
    // A late receipt must not take focus from a queue edit or another chat.
    area.current?.focus();
    try {
      const attached = computer ? { files: [] } : await attachments();
      const shareExcerpt = tab?.elements?.some((element) => element.share);
      const browser =
        tab && !shareExcerpt
          ? await reviewTabMention(call, tab, workspace.id, target?.id, signal, conversationId)
          : undefined;
      const words = browser ? [text.trim(), browser.scope].filter(Boolean).join("\n\n") : text.trim();
      const draft: Draft = {
        text: element ? quoteElement(words, element.lines) : words,
        ...(tab && shareExcerpt && { browserExcerpt: { tab, signal } }),
        ...attached,
        mode: otherRequest ? "queue" : canSteer ? now : undefined,
        ...(tab
          ? { to: [tab.agent], browser_tab: tab.id }
          : computer
            ? { to: [computer.id], computer: computer.selection }
            : request),
        ...(mentioned.length > 0 && { explicitTo: true }),
        reply_to: replyTo,
        ...(quoting && { quotes }),
        returnTo: withResult ? returnTo : undefined,
        ...(!conversationId && owner && choice ? { choice } : {}),
      };
      if (route && onRoute) {
        if (!(await onRoute(draft))) {
          const next = draftSource.get();
          if (!hasContents(next) && !next.choice) restore(draftSource, outgoing);
          else draftSource.set((d) => recoverRejected(d, outgoing));
          return;
        }
      } else {
        if (selectedMentions?.length) {
          await reviewAgentMentions(call, workspace.id, selectedMentions).catch((error: unknown) => {
            void queries.invalidateQueries({ queryKey: ["agents.list", workspace.id] });
            void queries.invalidateQueries({ queryKey: ["people.me", workspace.id] });
            throw error;
          });
        }
        const referenceNote = await reviewContextMentions(call, workspace.id, contextMentions);
        await onSend(
          referenceNote
            ? { ...draft, text: [draft.text, referenceNote].filter(Boolean).join("\n\n") }
            : draft,
          { source: draftSource, key: draftKey, id: outgoing },
        );
      }
      removeSaved(draftSource, outgoing);
      setMode(undefined);
      if (element) dropSentElement();
    } catch (e) {
      const error = asError(e);
      const next = draftSource.get();
      if (error.code !== "uncertain") {
        if (!hasContents(next) && !next.choice) restore(draftSource, outgoing, "rejected");
        else draftSource.set((d) => recoverRejected(d, outgoing));
      } else {
        if (scratch) restore(draftSource, outgoing);
        if (element) dropSentElement();
      }
      const indices = (error.data as { unavailable_quotes?: unknown } | null)?.unavailable_quotes;
      if (quoting && Array.isArray(indices)) {
        setStaleQuotes({
          key: draftKey,
          passages: new Set(
            indices.flatMap((index) =>
              Number.isInteger(index) && quotes[index] ? [quoteKey(quotes[index])] : [],
            ),
          ),
        });
        void queries.invalidateQueries({ queryKey: ["messages.get", workspace.id] });
      }
      if (computer) throw e;
      toastError(error);
    } finally {
      setSending(false);
    }
  };
  const onKeyDown = (e: KeyboardEvent<HTMLTextAreaElement>) => {
    if (e.defaultPrevented || suggest.composing || e.nativeEvent.isComposing || e.nativeEvent.keyCode === 229)
      return;
    if (privateSide && comboOf(e.nativeEvent) === "mod+.") {
      e.preventDefault();
      if (!stopping && !e.repeat) onStop?.();
      return;
    }
    const escape = e.key === "Escape" && !e.shiftKey && !e.metaKey && !e.ctrlKey && !e.altKey;
    if (voice.mode && escape) {
      e.preventDefault();
      e.stopPropagation();
      if (!e.repeat) voice.dictate();
      return;
    }
    const action = sendKey(e.nativeEvent, enterSends);
    if (action === "ignore") {
      e.preventDefault();
      return;
    }
    if (!side && !compact && suggest.onKeyDown(e)) return;
    const held = e.metaKey || e.ctrlKey;
    if (e.key.toLowerCase() === "s" && held && !e.shiftKey && !e.altKey && save) {
      e.preventDefault();
      save();
      return;
    }
    if (action) {
      e.preventDefault();
      void send(!privateSide && action === "alternate");
    } else if (escape && replying) {
      e.stopPropagation();
      clearReply();
    } else if (escape && !e.defaultPrevented && area.current?.closest("[data-chat-main]") && focusList()) {
      e.preventDefault();
    }
  };
  // Hand the editor to the other mode only when no operation needs this one.
  const modeBusy = sending || talking || dictating || uploading;
  useLayoutEffect(() => {
    onModeBusy?.(modeBusy);
    return () => onModeBusy?.(false);
  }, [modeBusy, onModeBusy]);
  const onPaste = (e: ClipboardEvent) => {
    if (!e.clipboardData.files.length) return;
    e.preventDefault();
    if (!side) add(e.clipboardData.files);
  };

  const retryOriginal = async () => {
    if (waiting || sending || draftSource.get() !== draft || (quoting && (!quoteSupported || !mayRead)))
      return;
    const pins = draft.files.flatMap(({ file }) => (file ? [file] : []));
    if (pins.length !== draft.files.length) {
      toastError(channelRecoveryError());
      return;
    }
    setSending(true);
    const id = park(draftSource, true);
    try {
      const referenceNote = await reviewContextMentions(call, workspace.id, contextMentions);
      await onSend(
        {
          text: [draft.text.trim(), referenceNote].filter(Boolean).join("\n\n"),
          files: pins.map((file) => file.id),
          ...(pins.length && { expect_files: pins }),
          ...(quoting && { quotes }),
          to: [],
        },
        { source: draftSource, key: draftKey, id },
      );
      removeSaved(draftSource, id);
    } catch (e) {
      const current = draftSource.get();
      const error = asError(e);
      const indices = (error.data as { unavailable_quotes?: unknown } | null)?.unavailable_quotes;
      if (quoting && error.code === "conflict" && Array.isArray(indices)) {
        draftSource.set((d) => ({
          ...d,
          saved: d.saved.map((entry) =>
            entry.id === id ? { ...entry, channelReceipt: undefined, uncertain: false } : entry,
          ),
        }));
        if (!hasContents(current) && !current.choice) restore(draftSource, id);
        setStaleQuotes({
          key: draftKey,
          passages: new Set(
            indices.flatMap((index) =>
              Number.isInteger(index) && quotes[index] ? [quoteKey(quotes[index])] : [],
            ),
          ),
        });
        void queries.invalidateQueries({ queryKey: ["messages.get", workspace.id] });
        toastError(error);
      } else {
        if (!hasContents(current) && !current.choice) restore(draftSource, id);
        const receipt = draft.channelReceipt;
        if (receipt?.direct && draftSource.get().channelReceipt?.id === receipt.id) {
          setUnconfirmed(receipt.id);
        } else {
          toastError(channelRecoveryError());
        }
      }
    } finally {
      setSending(false);
    }
  };
  if (recovering)
    return (
      <div data-screen-composer="" className="rounded-xl border border-field/60 bg-surface">
        {draft.channelReceipt?.direct && (
          <p className="px-3.5 pt-3 text-sm font-medium text-fg2">{t("Original message")}</p>
        )}
        <textarea
          ref={area}
          data-message=""
          rows={1}
          value={savedText}
          aria-label={t("Draft awaiting delivery confirmation")}
          readOnly
          className="block w-full resize-none bg-transparent px-3.5 pt-3 text-read outline-none"
        />
        {draft.files.length > 0 && (
          <p className="px-3 text-sm wrap-anywhere text-fg2">
            {draft.files.map(({ name }) => name).join(", ")}
          </p>
        )}
        {conversationId && <DraftQuoteList quotes={quotes} chat={conversationId} />}
        <DraftTools
          source={draftSource}
          save={save}
          busy={sending}
          retryFailed={unconfirmed === draft.channelReceipt?.id}
          focus={() => area.current?.focus()}
        />
        <div className="flex justify-end p-1.5">
          <Button
            kind="primary"
            busy={sending}
            disabled={waiting || (quoting && (!quoteSupported || !mayRead))}
            onClick={() => void retryOriginal()}
          >
            {draft.channelReceipt?.direct ? t("Retry this message") : t("Retry original send")}
          </Button>
        </div>
      </div>
    );

  return (
    <div data-screen-composer="" className="relative min-w-0">
      {suggest.dialog}
      {suggest.list}
      <div
        className={conversation ? "@container flex min-w-0 flex-wrap items-center gap-x-1 pb-1" : "contents"}
      >
        {conversation &&
          !onModeBusy &&
          (isMemberChat(conversation) ? (
            <MemberMemory key={conversation.id} chat={conversation} />
          ) : (
            <Audience more={more} />
          ))}
        {group && (
          <p
            id={groupId}
            className="max-h-20 min-w-0 overflow-y-auto px-1 py-1 text-xs wrap-anywhere text-fg2"
          >
            {t("Agents in this chat")} · {team.map((agent) => agentName(agent)).join(", ")}
          </p>
        )}
        <ChatModel
          more={more}
          key={"model" + draftKey}
          conversation={conversation}
          readOnly={isMemberChat(conversation) || !!conversation?.channel_id}
          team={conversationId ? team : (recipients ?? team.filter((a) => a.lead))}
          choice={choice}
          disabled={sending || dictating}
          onChoose={(v) => draftSource.set((d) => ({ ...d, choice: v }))}
        />
        {recent}
        {messages &&
          conversation &&
          !privateSide &&
          owner &&
          !side &&
          !hasContents(draft) &&
          !element &&
          !sending &&
          !working &&
          !talking &&
          !dictating && (
            <NextQuestion
              more={more}
              chat={conversation}
              messages={messages}
              identity={draftKey}
              input={area}
              source={draftSource}
            />
          )}
      </div>
      <div className="rounded-[1.125rem] border border-field/55 bg-surface shadow-[0_1px_2px_var(--line-soft),0_7px_24px_-10px_var(--scrim)] transition-[border-color,box-shadow] duration-150 hover:border-field/80 focus-within:border-accent-strong focus-within:ring-2 focus-within:ring-accent/10 focus-within:hover:border-accent-strong motion-reduce:transition-none">
        {homeSource}
        {suggest.agents.chips}
        {suggest.references.chips}
        {suggest.chip}
        {suggest.toolChip}
        {suggest.tabs.chip}
        {suggest.unfinished}
        {teamChanged && (
          <div role="alert" className="space-y-1 px-3 pt-2 text-sm wrap-anywhere">
            <p>{t("The team changed. Check the first agent and any mentions before sending.")}</p>
            <p>{team.map((a) => a.name).join(", ")}</p>
            <Button size="sm" onClick={() => draftSource.set((d) => ({ ...d, team: roster }))}>
              {t("Use current team")}
            </Button>
          </div>
        )}
        {replying && (
          <p className="flex items-center gap-2 border-b border-line py-1 pl-3.5 pr-1 text-sm text-fg2">
            <span className="max-h-20 min-w-0 flex-1 overflow-y-auto wrap-anywhere">
              {reply && !removed ? (
                <>
                  <span className="text-mute">{t("Replying to")}</span> {textOf(reply.parts) || t("Message")}
                </>
              ) : original.isFetching ? (
                t("Checking the original message")
              ) : (
                <span role="alert">
                  {t("Original message unavailable. Remove the reply or choose another message.")}
                </span>
              )}
            </span>
            <IconButton size="sm" icon={X} label={t("Do not reply to this")} onClick={clearReply} />
          </p>
        )}
        {conversationId && !side && (
          <DraftQuoteList
            quotes={quotes}
            chat={conversationId}
            stale={staleQuotes?.key === draftKey ? staleQuotes.passages : undefined}
            change={sending ? undefined : editQuote}
            remove={
              sending
                ? undefined
                : (passage, keep) =>
                    draftSource.set((d) => {
                      const quotes = d.quotes ?? [];
                      const index = quotes.findIndex((q) => quoteKey(q) === quoteKey(passage));
                      return index < 0 ? d : { ...d, ...withoutPassage(quotes, index, d.text, keep) };
                    })
            }
          />
        )}
        {quoteTooLong && (
          <p role="alert" className="px-3 text-sm text-fail">
            {t("The message and quote comments are too long.")}
          </p>
        )}
        {quoteConflict && (
          <p role="alert" className="px-3 text-sm text-fail">
            {t("Remove selected tools, skills, or browser context before sending quoted passages.")}
          </p>
        )}
        {quoting && !quoteSupported && (
          <p role="alert" className="px-3 text-sm text-fail">
            {t("This engine cannot send quoted passages.")}
          </p>
        )}
        <AttachmentTray state={tray} busy={sending} />
        {element && (
          <ElementPreview
            lines={element.lines}
            remove={() => setPickedElement(undefined)}
            disabled={sending}
          />
        )}
        <textarea
          ref={area}
          data-message=""
          autoComplete="off"
          spellCheck={side ? false : undefined}
          data-draft-busy={sending ? "" : undefined}
          data-chat-recording={talking || dictating ? "" : undefined}
          rows={1}
          value={text}
          placeholder={placeholder}
          aria-label={placeholder}
          aria-describedby={description}
          onChange={(e) => {
            suggest.onSelect(e);
            setText(e.currentTarget.value);
          }}
          onKeyDown={onKeyDown}
          onSelect={suggest.onSelect}
          onCompositionStart={() => suggest.setComposing(true)}
          onCompositionEnd={(e) => {
            suggest.onSelect(e);
            suggest.setComposing(false);
          }}
          onPaste={onPaste}
          className={cx(
            "block max-h-[min(260px,32dvh)] w-full resize-none bg-transparent pb-1 text-read outline-none touch:text-[16px]",
            desktop ? "px-4.5 pt-3.5" : "px-4 pt-3",
          )}
          {...suggest.aria}
        />
        {owner && !scratch && !side && !sending && !talking && !dictating && (
          <ChatMeeting key={"meeting" + draftKey} text={text} />
        )}
        <VoiceLine v={voice} />
        {compact && (
          <p id={compactHint} role="status" className="px-3 py-1 text-sm text-fg2">
            {compactError ?? t("Shorten chat history when this chat is idle. This can use AI credits.")}
          </p>
        )}
        {side && replying && (
          <p className="px-3 py-1 text-sm text-fg2">{t("Remove the reply before asking a side question.")}</p>
        )}
        {side && !replying && (
          <p className="px-3 text-sm text-mute" role="status">
            {!aside.enabled ? (
              t("You cannot open a side conversation here.")
            ) : mentioned.length ? (
              t("Remove agent mentions before asking a side question.")
            ) : hasReferences ? (
              t("Remove references before asking a side question.")
            ) : quoting ? (
              t("Remove quoted passages before asking a side question.")
            ) : sideBlocked ? (
              t("Remove attachments and selected tools before asking a side question.")
            ) : (
              <>
                {t("Ask something on the side")} · {sideNotice()}
              </>
            )}
          </p>
        )}
        {privateSide && (
          <p
            id={sideStatusId}
            role="status"
            className={sideStatus ? "px-3 py-1 text-sm text-fg2" : "sr-only"}
          >
            {sideStatus}
          </p>
        )}
        {failed && (
          <p role="alert" className="px-3 text-sm text-fail">
            {files.some((f) => f.failed && f.transfer)
              ? t("Remove the failed attachment or retry it before sending.")
              : t("Remove the failed attachment or add it again before sending.")}
          </p>
        )}
        {returnTo && !hasReferences && !empty && (
          <Button
            kind="ghost"
            size="sm"
            className="mx-2 mt-1 h-auto! max-w-[calc(100%-1rem)] self-start py-1 whitespace-normal!"
            disabled={waiting || blocked || failed || uploading || sending}
            onClick={() => void send(false, undefined, true)}
          >
            {t("Send and post result in main chat")}
          </Button>
        )}
        <div
          data-composer-controls=""
          className={cx(
            "@container/controls flex min-w-0 flex-wrap items-center gap-y-1",
            desktop ? "gap-x-1 px-2.5 pb-2.5 pt-1.5" : "px-2 pb-2 pt-1",
          )}
        >
          <input
            ref={pick}
            type="file"
            multiple
            hidden
            onChange={(e) => {
              add(e.target.files ?? []);
              e.target.value = "";
            }}
          />
          {!privateSide && (
            <Tip
              text={
                tray.automatic
                  ? t("Attachments are saved in workspace Files immediately.")
                  : t("Files stay here until you send or save them.")
              }
            >
              <IconButton
                disabled={side || !allowed}
                icon={Paperclip}
                className={iconClass}
                label={t("Attach files")}
                plainTip
                onClick={() => pick.current?.click()}
              />
            </Tip>
          )}
          {!side && !privateSide && (
            <>
              <ComposerTools
                more={more}
                key={"tools" + draftKey}
                suggest={suggest}
                group={team.length > 1}
                sending={sending}
                voiceActive={dictating || talking}
                element={
                  owner && !scratch
                    ? {
                        disabled: compact || sending || quoting || !!element || dictating || talking,
                        attach: (lines) => setPickedElement({ key: draftKey, lines }),
                        returnTo: area,
                      }
                    : undefined
                }
                addNotes={(words) => {
                  setText([draftSource.get().text, words].filter(Boolean).join("\n\n"));
                  area.current?.focus();
                }}
                teach={
                  owner && !scratch && !conversation?.channel_id
                    ? {
                        returnTo: area,
                        teacher:
                          direct &&
                          target?.state === "active" &&
                          !target.hidden &&
                          !conversation?.routine_run_id &&
                          (!conversationId || conversation?.state === "open")
                            ? { agent: target, conversationId }
                            : undefined,
                        adapt: (prompt) => {
                          const now = draftSource.get().text;
                          if (!now.endsWith(prompt)) setText([now, prompt].filter(Boolean).join("\n\n"));
                        },
                      }
                    : undefined
                }
              />
              {owner && !scratch && (conversationId || areaKey === "new") && (
                <>
                  <BrowserBeside
                    more={more}
                    key={"browser" + draftKey}
                    chat={conversationId ?? "new"}
                    mention={suggest.tabs.beside}
                  />
                  <ChatComputer
                    more={more}
                    key={"computer" + draftKey + ":" + target?.id}
                    draft={draftSource}
                    conversation={conversation}
                    agent={target}
                    disabled={
                      compact || sending || quoting || hasReferences || !!element || dictating || talking
                    }
                    send={(selection, id) => send(false, { selection, id })}
                  />
                </>
              )}
              <AskScreen
                more={more}
                shortcut={!!scratch && !trayScreen}
                prompt={trayScreen}
                key={draftKey}
                disabled={sending}
                attach={attachSelection}
              />
              {!scratch && (
                <DraftTools
                  more={more}
                  key={"drafts" + draftKey}
                  inline
                  source={draftSource}
                  save={save}
                  busy={sending || !!element}
                  focus={() => area.current?.focus()}
                />
              )}
              <ChatConnections
                key={"connect" + draftKey + ":" + (connectRecipient?.agent.id ?? "")}
                text={text}
                recipient={connectRecipient}
              />
              {under && <div className="flex min-w-0 flex-wrap items-center gap-1">{under}</div>}
            </>
          )}
          <div className="ml-auto flex min-w-0 max-w-full flex-wrap items-center justify-end gap-x-0.5 gap-y-1">
            {!privateSide && (!side || voice.mode) && (
              <VoiceButtons v={voice} disabled={sending || talking} className={iconClass} />
            )}
            {!privateSide &&
              !side &&
              !scratch &&
              (conversationId || areaKey === "home" || areaKey === "new") && (
                <VoiceMode
                  more={more}
                  key={"talk-" + draftKey}
                  home={areaKey === "home" && owner && target ? { agent: target.id } : undefined}
                  onVisible={setTalking}
                  conversationId={conversationId}
                  choice={owner ? choice : undefined}
                  recipients={
                    recipients ??
                    (conversation
                      ? team.filter((a) => conversation.agent_ids.includes(a.id))
                      : team.filter((a) => a.lead))
                  }
                  source={draftSource}
                  disabled={
                    sending ||
                    quoting ||
                    hasReferences ||
                    !!element ||
                    dictating ||
                    (areaKey === "home" && recipients?.length === 0)
                  }
                />
              )}
            {otherRequest && !empty && !side && !compact && (
              <span
                className="whitespace-nowrap px-1 text-xs text-mute"
                title={t("After the work in progress")}
              >
                {t("After this")}
              </span>
            )}
            {canSteer && !empty && (
              <Menu
                label={t("When to deliver it")}
                items={[
                  {
                    label: t("Into the work in progress"),
                    hint: t("They read it now and adjust"),
                    checked: mode === "steer",
                    onSelect: () => setMode("steer"),
                  },
                  {
                    label: t("After the work in progress"),
                    hint: t("It waits in line"),
                    checked: mode === "queue",
                    onSelect: () => setMode("queue"),
                  },
                ]}
                trigger={
                  <Button kind="ghost" size="sm" className="gap-1 rounded-full! bg-inner px-2! touch:h-10">
                    {mode === "steer" ? t("Now") : t("After this")}
                    <ChevronDown size={13} aria-hidden />
                  </Button>
                }
              />
            )}
            {onStop && (
              <IconButton
                icon={StopIcon}
                label={t("Stop")}
                shortcut="mod+."
                kind={desktop && empty && !privateSide ? "primary" : "plain"}
                className={cx(
                  "rounded-full! [&>svg]:size-3.5 [&>svg]:fill-current",
                  desktop && "size-9! touch:size-10!",
                )}
                onClick={onStop}
                aria-busy={stopping || undefined}
                disabled={stopping}
              />
            )}
            {onRoute &&
              !compact &&
              !side &&
              !replying &&
              !quoting &&
              !mentioned.length &&
              !hasReferences &&
              text.trim() &&
              !tab &&
              !element &&
              !suggest.pin &&
              !suggest.tool &&
              !voice.mode &&
              !talking && (
                <IconButton
                  icon={UsersRound}
                  label={t("Review who will answer")}
                  disabled={
                    sending || waiting || replyBlocked || blocked || failed || uploading || sideBlocked
                  }
                  onClick={() => void send(false, undefined, false, true)}
                />
              )}
            {(privateSide || !onStop || !empty) && (
              <Tip
                text={
                  <span className="flex items-center gap-2">
                    {t("Send")} <Keys combo={enterSends ? "enter" : "mod+enter"} />
                  </span>
                }
              >
                <button
                  type="button"
                  aria-label={t("Send")}
                  aria-busy={sending || undefined}
                  aria-keyshortcuts={enterSends ? "Enter" : isMac ? "Meta+Enter" : "Control+Enter"}
                  aria-describedby={description}
                  aria-disabled={
                    waiting ||
                    empty ||
                    replyBlocked ||
                    blocked ||
                    suggest.composing ||
                    failed ||
                    uploading ||
                    sending ||
                    sideBlocked ||
                    undefined
                  }
                  onClick={() => void send()}
                  className={cx(
                    "ml-1 grid shrink-0 place-items-center rounded-full bg-accent text-accent-ink transition-[background-color,scale] duration-150 hover:not-aria-disabled:bg-accent-strong active:not-aria-disabled:scale-95 aria-disabled:bg-wash aria-disabled:text-mute motion-reduce:transition-none motion-reduce:active:scale-100 touch:size-10",
                    desktop ? "size-9" : "size-8",
                  )}
                >
                  {sending ? <Spinner /> : <ArrowUp size={18} strokeWidth={2.25} aria-hidden />}
                </button>
              </Tip>
            )}
          </div>
        </div>
      </div>
    </div>
  );
}

const escape = (s: string) => s.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
export const mentions = (text: string, name: string) =>
  new RegExp(`(^|\\s)@${escape(name)}(?![\\w])`, "i").test(text);

export const SendHint = () => (
  <span className="text-xs text-mute">
    <Keys combo="enter" /> {t("sends")}
  </span>
);
