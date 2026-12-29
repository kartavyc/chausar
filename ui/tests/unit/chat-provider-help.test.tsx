import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, expect, it } from "vitest";
import type { Message, ToolPart } from "@/engine";
import { ProviderHelpDetails, providerHelpSummary } from "@/features/chat/provider-help";
import { providerHelpPart, providerHelpSource } from "@/features/chat/provider-help-source";
import { prefs } from "@/kit/prefs";

const original = prefs.get();
afterEach(() => prefs.set(original));

it("shows count-only ACP progress and the last count when an interrupted reply is reloaded", () => {
  const hidden = "private fixture child data";
  const live: ToolPart = {
    type: "tool",
    name: "provider_helper",
    call: "helper_local",
    title: hidden,
    state: "running",
    input: {
      provider: "acp",
      status: "running",
      calls: 2,
      role: null,
      actions: [],
      childSessionId: hidden,
      description: hidden,
      rawInput: hidden,
    },
    output: hidden,
  };
  const render = (step: ToolPart) =>
    renderToStaticMarkup(<ProviderHelpDetails summary={providerHelpSummary(step)} />);

  prefs.set({ ...original, language: "en" });
  const active = render(live);
  expect(active).toContain("Working");
  expect(active).toContain("2 tool calls");
  expect(active).not.toContain(hidden);

  const saved: Message = {
    id: "msg_reply",
    seq: 1,
    workspace_id: "ws_1",
    conversation_id: "cvt_chat",
    sender: { kind: "agent", agent_id: "agt_1" },
    state: "complete",
    parts: [
      { type: "text", text: "Reply" },
      { ...live, state: "interrupted" },
    ],
    pinned: false,
    reactions: [],
    created_at: 0,
    updated_at: 0,
  };
  const source = providerHelpSource("cvt_chat:cvt_chat:msg_reply:1")!;
  const reloaded = providerHelpPart(JSON.parse(JSON.stringify(saved)), source, saved.workspace_id)!;
  expect(providerHelpSummary(reloaded).name).toBe("ACP helper");
  const stopped = render(reloaded);
  expect(stopped).toContain("Updates stopped");
  expect(stopped).toContain("2 tool calls");
  expect(stopped).not.toContain("Reported finished");
  expect(stopped).not.toContain(hidden);

  prefs.set({ ...original, language: "hi" });
  expect(render(reloaded)).toContain("अपडेट रुक गए");
});

it("does not resume a provider helper from a stale part in the saved reply panel", () => {
  const source = { chat: "chat", message: "reply", index: 0 };
  const tool: ToolPart = {
    type: "tool",
    call: "one",
    name: "provider_helper",
    state: "running",
    title: "Private",
    input: { provider: "acp", status: "running" },
  };
  const message = {
    id: "reply",
    conversation_id: "chat",
    workspace_id: "local",
    sender: { kind: "agent", agent_id: "actor" },
    state: "complete",
    parts: [tool],
  } as Message;
  const part = providerHelpPart(message, source, "local");
  expect(part?.state).toBe("interrupted");
  expect(tool.state).toBe("running");
});
