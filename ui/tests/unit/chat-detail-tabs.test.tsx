import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, describe, expect, it } from "vitest";
import type { Conversation, Message, ToolPart } from "@/engine";
import { channelSettingsTarget } from "@/features/chat/channel-settings-entry";
import { ProviderHelpDetails, providerHelpSummary } from "@/features/chat/provider-help";
import {
  isProviderReplyThread,
  providerHelpPart,
  providerHelpSource,
} from "@/features/chat/provider-help-source";
import { prefs } from "@/kit/prefs";

const original = prefs.get();
afterEach(() => prefs.set(original));

describe("provider report tabs", () => {
  const privateWords = "fixture hidden provider words";
  const helper: ToolPart = {
    type: "tool",
    call: privateWords,
    title: privateWords,
    name: "provider_helper",
    state: "done",
    input: { provider: "codex", status: "done", role: "review", calls: 2, actions: [privateWords, "read"] },
    output: privateWords,
  };
  const message: Message = {
    id: "msg_reply",
    seq: 1,
    workspace_id: "ws_1",
    conversation_id: "cvt_chat",
    sender: { kind: "agent", agent_id: "agt_1" },
    state: "complete",
    parts: [{ type: "text", text: "Reply" }, helper],
    pinned: false,
    reactions: [],
    created_at: 0,
    updated_at: 0,
  };

  it("reads the exact helper part from the current workspace, chat and agent reply", () => {
    const source = providerHelpSource("cvt_chat:cvt_chat:msg_reply:1")!;
    expect(providerHelpPart(message, source, "ws_1")).toBe(helper);
    expect(providerHelpPart(message, source, "ws_other")).toBeUndefined();
    expect(providerHelpPart({ ...message, conversation_id: "cvt_other" }, source, "ws_1")).toBeUndefined();
    expect(providerHelpPart({ ...message, id: "msg_other" }, source, "ws_1")).toBeUndefined();
    expect(providerHelpPart({ ...message, sender: { kind: "owner" } }, source, "ws_1")).toBeUndefined();
    expect(providerHelpPart({ ...message, parts: [helper] }, source, "ws_1")).toBeUndefined();
    expect(
      providerHelpPart({ ...message, parts: [helper, { ...helper, name: "files.read" }] }, source, "ws_1"),
    ).toBeUndefined();
    expect(providerHelpSource("cvt_chat:cvt_chat:msg_reply:-1")).toBeUndefined();
    expect(providerHelpSource("cvt_chat:cvt_chat:msg_reply:9007199254740992")).toBeUndefined();
  });

  it("shows reported progress in English and Hindi while omitting raw and legacy fields", () => {
    const render = (step: ToolPart) =>
      renderToStaticMarkup(<ProviderHelpDetails summary={providerHelpSummary(step)} />);
    prefs.set({ ...original, language: "en" });
    expect(render(helper)).toContain("Reported finished");
    expect(render(helper)).toContain("Read a file");
    expect(render(helper)).not.toContain(privateWords);
    const legacy = { ...helper, name: "helper", input: { prompt: privateWords, description: privateWords } };
    expect(render(legacy)).toContain("No action details reported.");
    expect(render(legacy)).not.toContain(privateWords);
    prefs.set({ ...original, language: "hi" });
    expect(render(helper)).toContain("पूरा होने की सूचना मिली");
  });
});

it("binds the channel settings to the root of the current open team chat or discussion", () => {
  const chat = {
    id: "cvt_discussion",
    workspace_id: "ws_1",
    channel_id: "cvt_channel",
    kind: "group",
    state: "open",
    origin: "chat",
  } as Conversation;
  expect(channelSettingsTarget(chat, chat.id, chat.workspace_id)).toBe("cvt_channel");
  expect(channelSettingsTarget({ ...chat, channel_id: null }, chat.id, chat.workspace_id)).toBe(chat.id);
  expect(channelSettingsTarget(chat, "cvt_other", chat.workspace_id)).toBeUndefined();
  expect(channelSettingsTarget(chat, chat.id, "ws_other")).toBeUndefined();
  for (const ineligible of [
    { ...chat, channel_state: "archived" as const },
    { ...chat, state: "archived" as const },
    { ...chat, kind: "direct" as const },
    { ...chat, parent_id: "cvt_parent" },
    { ...chat, origin: "history_import" },
  ]) {
    expect(channelSettingsTarget(ineligible, chat.id, chat.workspace_id)).toBeUndefined();
  }
});

it("allows provider reports from related side chats and discussions only", () => {
  const room = {
    id: "cvt_room",
    workspace_id: "ws_1",
    kind: "group",
    state: "open",
    origin: "chat",
    agent_ids: ["agt_1", "agt_2"],
  } as Conversation;
  const discussion = { ...room, id: "cvt_discussion", channel_id: room.id };
  const side = { ...room, id: "cvt_side", kind: "side" as const, parent_id: room.id };
  expect(isProviderReplyThread(room, discussion)).toBe(true);
  expect(isProviderReplyThread(room, side)).toBe(true);
  expect(isProviderReplyThread(room, { ...side, parent_id: "cvt_other" })).toBe(false);
  expect(isProviderReplyThread(room, { ...discussion, channel_id: "cvt_other" })).toBe(false);
  expect(isProviderReplyThread(room, { ...side, workspace_id: "ws_other" })).toBe(false);
});
