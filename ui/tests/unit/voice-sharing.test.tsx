import { act, useLayoutEffect } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { VoiceStatus } from "@/contracts";
import { base64, Ear, wav } from "@/features/chat/voice";
import { useVoiceCall, type VoiceTarget } from "@/features/chat/voice-call";
import { useVoiceSharing, VoiceSegments } from "@/features/chat/voice-sharing";
import { Document } from "./fake-dom";

const recipient = {
  agent_id: "mira",
  model: "sample",
  provider_id: "fixture",
  provider_name: "Test provider",
  client_id: "first",
};
let current: typeof recipient | null;
let root: Root;

let voice: ReturnType<typeof useVoiceCall>;
let sharing: ReturnType<typeof useVoiceSharing>;
const call = vi.fn();
const created = { id: "created", kind: "direct", agent_ids: ["mira"] };
const source = { set: vi.fn() };
const consent: VoiceStatus = {
  listen: "this_computer",
  ready: true,
  hindi: true,
  keep: false,
  kept: 0,
  missing: [],
};

vi.mock("@/engine", () => ({
  useCall: () => call,
  useOp: (op: string) => ({ data: op === "voice.chat_target" ? current : [] }),
  useHas: () => true,
  useStatus: () => ({ state: "online" }),
  asError: (error: unknown) => error,
  EngineError: Error,
}));
vi.mock("@/features/chat/voice-playback", () => ({
  useVoicePlayback: () => ({ finish: vi.fn(), interrupt: vi.fn(), cancelResume: vi.fn(), cutIn: () => null }),
}));
vi.mock("@/features/agents/use-agents", () => ({ usePeople: () => ({ mine: () => true }) }));
vi.mock("@/shell/router", () => ({ go: vi.fn() }));
vi.mock("@/features/chat/voice-stream", () => ({ liveTurn: vi.fn() }));
vi.mock("@/features/chat/voice-input", () => ({
  useVoiceInput: () => ({ language: "hi", settings: { hold: false, pause: 900 } }),
}));
vi.mock("@/kit", () => ({ store: () => ({}), useStore: vi.fn(), prefs: { get: () => ({}) } }));
vi.mock("@/i18n", () => ({ t: (s: string) => s, locale: () => "hi" }));

function Call({ owner = true, fresh = false }: { owner?: boolean; fresh?: boolean }) {
  const target = {
    recipients: [{ id: "mira" }],
    conversationId: fresh ? undefined : "room",
    source,
  } as unknown as VoiceTarget;
  const v = useVoiceCall(target, false, false);
  const s = useVoiceSharing(target, owner);
  useLayoutEffect(() => {
    voice = v;
    sharing = s;
  });
  return null;
}

beforeEach(() => {
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  const page = new Document();
  vi.stubGlobal("document", page);
  vi.stubGlobal("window", Object.assign(new EventTarget(), { HTMLIFrameElement: class {} }));
  page.defaultView = window;
  root = createRoot(page.body as unknown as HTMLElement);
  current = recipient;
  vi.spyOn(Ear.prototype, "start").mockResolvedValue(undefined);
  vi.spyOn(Ear.prototype, "stop").mockImplementation(() => {});
  call.mockImplementation(async (op: string) => {
    if (op === "messages.list") return [];
    if (op === "conversations.create") return created;
    return {};
  });
});

afterEach(async () => {
  await act(() => root.unmount());
  vi.restoreAllMocks();
  vi.clearAllMocks();
  vi.unstubAllGlobals();
});

async function begin(share = false) {
  if (share) await act(() => sharing.choose(recipient));
  await act(() => voice.begin(consent, true, sharing.permission));
}

async function say(text: string, sample = 0.125) {
  const audio = wav([new Float32Array(4000).fill(sample)]);
  call.mockResolvedValueOnce({ text });
  await act(async () => {
    const ear = vi.mocked(Ear.prototype.start).mock.contexts.at(-1) as Ear;
    ear.onStart();
    ear.onUtterance(audio, performance.now());
  });
  await vi.waitFor(async () => {
    await act(async () => {
      await new Promise<void>((resolve) => setImmediate(resolve));
    });
    expect(voice.writing).toBe(0);
  });
  expect(voice.error).toBeFalsy();
  return audio;
}

it("sends only words by default, even with a capable model, and offers no choice to a member", async () => {
  await act(() => root.render(<Call />));
  expect(sharing.available).toEqual(recipient);
  expect(sharing.approved).toBeUndefined();
  await begin();
  await say("कल क्या है?");
  expect(call).toHaveBeenLastCalledWith(
    "messages.send",
    expect.objectContaining({ text: "कल क्या है?", spoken: true }),
  );
  expect(call.mock.calls.at(-1)?.[1]).not.toHaveProperty("audio");
  await act(() => root.render(<Call owner={false} />));
  expect(sharing.available).toBeNull();
  current = null;
  await act(() => root.render(<Call />));
  expect(sharing.available).toBeNull();
});

it("attaches only the approved complete Hindi turn, never a local command or a replacement account", async () => {
  await act(() => root.render(<Call />));
  await begin(true);
  await say("पढ़ना रोको।");
  expect(call.mock.calls.filter(([op]) => op === "voice.send_message")).toHaveLength(0);
  await say("कल");
  await say("क्या है?", 0.25);
  const audio = await base64(wav([new Float32Array(4000).fill(0.125), new Float32Array(4000).fill(0.25)]));
  expect(call).toHaveBeenLastCalledWith("voice.send_message", {
    conversation_id: "room",
    text: "कल क्या है?",
    recipient,
    audio,
  });
  current = { ...recipient, client_id: "replacement" };
  await act(() => root.render(<Call />));
  expect(sharing.approved).toBeUndefined();
  await say("फिर से बताओ।");
  expect(call).toHaveBeenLastCalledWith("messages.send", expect.objectContaining({ text: "फिर से बताओ।" }));
  expect(source.set).not.toHaveBeenCalled();
});

it("keeps the original WAV out of new-chat drafts and discards consent on exit", async () => {
  await act(() => root.render(<Call fresh />));
  await begin(true);
  const original = await say("बताओ।");
  expect(call).toHaveBeenCalledWith("conversations.create", { agent_ids: ["mira"] });
  expect(call).toHaveBeenLastCalledWith("voice.send_message", {
    conversation_id: created.id,
    text: "बताओ।",
    recipient,
    audio: await base64(original),
  });
  expect(source.set).not.toHaveBeenCalled();
  await act(() => root.render(null));
  await act(() => root.render(<Call fresh />));
  expect(sharing.approved).toBeUndefined();
});

it("sends only text if consent is withdrawn while the new room is being created", async () => {
  await act(() => root.render(<Call fresh />));
  await begin(true);
  let resume!: () => void;
  const gate = new Promise<void>((resolve) => {
    resume = resolve;
  });
  call.mockImplementation(async (op: string) => {
    if (op === "conversations.create") {
      await gate;
      return created;
    }
    return {};
  });
  call.mockResolvedValueOnce({ text: "Check tomorrow." });
  await act(async () => {
    const ear = vi.mocked(Ear.prototype.start).mock.contexts.at(-1) as Ear;
    ear.onStart();
    ear.onUtterance(wav([new Float32Array(4000)]), performance.now());
    await vi.waitFor(() =>
      expect(call).toHaveBeenCalledWith("conversations.create", { agent_ids: ["mira"] }),
    );
  });
  await act(() => sharing.choose(undefined));
  await act(async () => {
    resume();
  });
  expect(call).toHaveBeenLastCalledWith(
    "messages.send",
    expect.objectContaining({
      conversation_id: created.id,
      text: "Check tomorrow.",
      spoken: true,
    }),
  );
  expect(call.mock.calls.at(-1)?.[1]).not.toHaveProperty("audio");
  expect(call.mock.calls.some(([op]) => op === "voice.send_message")).toBe(false);
});

it("honours withdrawal while a sentence is unfinished and after the next microphone start", async () => {
  await act(() => root.render(<Call />));
  await begin(true);
  await say("Please");
  await act(() => sharing.choose(undefined));
  await say("continue.");
  expect(call).toHaveBeenLastCalledWith(
    "messages.send",
    expect.objectContaining({ text: "Please continue." }),
  );
  await act(() => voice.mute());
  await begin();
  await say("Next question.");
  expect(call.mock.calls.some(([op]) => op === "voice.send_message")).toBe(false);
});

it("never attaches a truncated recording for a long multi-part message", async () => {
  const clips = new VoiceSegments();
  clips.add(new Blob([new Uint8Array(3_840_044)]));
  clips.add(wav([new Float32Array(4000)]));
  expect(await clips.finish(recipient)).toBeUndefined();
});

it("drops an unfinished clip when muted and keeps typed turns text-only", async () => {
  await act(() => root.render(<Call />));
  await begin(true);
  await say("आज");
  await act(() => voice.mute());
  expect(source.set).toHaveBeenCalledOnce();
  await begin();
  const next = await say("कल?", 0.25);
  expect(call).toHaveBeenLastCalledWith("voice.send_message", {
    conversation_id: "room",
    text: "कल?",
    recipient,
    audio: await base64(next),
  });
  await act(() => voice.keyboard());
  await act(() => voice.typeTurn("लिखा हुआ।"));
  expect(call).toHaveBeenLastCalledWith("messages.send", expect.objectContaining({ text: "लिखा हुआ।" }));
  expect(call.mock.calls.at(-1)?.[1]).not.toHaveProperty("audio");
  expect(call.mock.calls.at(-1)?.[1]).not.toHaveProperty("spoken");
});
