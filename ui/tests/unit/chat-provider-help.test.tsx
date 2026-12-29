import { Transcript } from "@/features/chat/live";
import { groupSteps } from "@/features/chat/steps";
import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, expect, it, vi } from "vitest";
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

it("keeps adjacent reports together and preserves each exact reply position", () => {
  const first: ToolPart = {
    type: "tool",
    name: "provider_helper",
    call: "one",
    state: "running",
    title: "private",
    input: { provider: "pi", status: "running", role: "review", calls: 1, actions: ["read"] },
  };
  const second = { ...first, call: "two" };
  const ordinary = { ...first, call: "three", name: "files.read" };
  const legacy = {
    ...first,
    call: "four",
    name: "helper",
    input: { prompt: "private", description: "private" },
  };
  const groups = groupSteps([first, second, ordinary, legacy]);
  expect(groups).toEqual([{ helpers: [first, second] }, [ordinary], { helpers: [legacy] }]);
  const pair = groups[0];
  expect(pair && !Array.isArray(pair) && pair.helpers[1]).toBe(second);
});

it("distinguishes a launch from success and shows Pi actions and failures in both languages", () => {
  const hidden = "private-fixture";
  const step: ToolPart = {
    type: "tool",
    name: "provider_helper",
    call: hidden,
    state: "done",
    title: hidden,
    input: {
      provider: "pi",
      status: "launched",
      role: "review",
      calls: 12,
      actions: ["read", "search", hidden],
      rawInput: hidden,
    },
    output: hidden,
  };
  for (const language of ["en", "hi"] as const) {
    prefs.set({ ...original, language });
    const hi = language === "hi";
    const summary = providerHelpSummary(step);
    expect(summary.name).toContain(hi ? "Pi का सहायक" : "Pi helper");
    expect(summary.status).toBe(hi ? "शुरू होने की सूचना मिली" : "Launch reported");
    const html = renderToStaticMarkup(<ProviderHelpDetails summary={summary} />);
    expect(html).toContain(hi ? "नतीजे की सूचना अभी नहीं मिली है" : "hasn’t reported the outcome");
    expect(html).toContain(hi ? "फ़ाइलें खोजें" : "Search files");
    expect(html).not.toContain(hidden);
    const failure = providerHelpSummary({
      ...step,
      state: "failed",
      input: { provider: "pi", status: "failed" },
    });
    expect(failure.launchOnly).toBe(false);
    expect(failure.status).toBe(hi ? "विफलता की सूचना मिली" : "Reported a failure");
    expect(failure.tone).toBe("trouble");
  }
});

it("reconciles a live helper with a missed result while its parent is still writing", () => {
  vi.stubGlobal("requestAnimationFrame", (run: () => void) => run());
  try {
    const store = new Transcript();
    const reply = (part: ToolPart) =>
      ({ id: "msg_reply", state: "writing", parts: [part], updated_at: 10 }) as Message;
    const step = (state: ToolPart["state"], status: string, calls: number): ToolPart => ({
      type: "tool",
      name: "provider_helper",
      call: "helper_local",
      title: "Provider helper",
      state,
      input: { provider: "claude", status, calls },
    });
    const signal = (part: ToolPart) => store.part({ message_id: "msg_reply", index: 0, part });
    const running = step("running", "running", 3);
    const failed = step("failed", "failed", 4);
    store.put([reply(step("done", "launched", 0))]);
    signal(running);
    signal(step("running", "running", 1));
    expect(store.partsOf("msg_reply")).toEqual([running]);
    store.newest([reply(failed)]);
    signal(running);
    expect(store.partsOf("msg_reply")).toEqual([failed]);
  } finally {
    vi.unstubAllGlobals();
  }
});
