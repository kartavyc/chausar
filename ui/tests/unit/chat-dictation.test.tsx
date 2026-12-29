import { act, useLayoutEffect } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { useVoice, VoiceLine } from "@/features/chat/talk";
import { Ear, recording, wav } from "@/features/chat/voice";
import { prefs, toast } from "@/kit";
import { Document } from "./fake-dom";

const original = prefs.get();
const call = vi.fn();
const status = {
  data: { ready: true, listen: "this_computer", keep: false, hindi: true },
  error: null as Error | null,
};
vi.mock("@/engine", () => ({
  useCall: () => call,
  useOp: () => status,
  asError: (e: unknown) => e,
}));
vi.mock("@/features/settings/target", () => ({}));
vi.mock("@/kit/toast", () => ({ toast: vi.fn(), toastError: vi.fn() }));
vi.mock("@/features/chat/voice-setup", () => ({}));
vi.mock("@/features/chat/voice-input", () => ({
  selectedInput: () => "",
  inputError: () => "Check microphone",
}));

let voice: ReturnType<typeof useVoice>;
let root: Root;
let page: Document;
const add = vi.fn();
function Draft({ name }: { name: string }) {
  const current = useVoice({ draftKey: name, chat: true, add: (text) => add(name, text) });
  useLayoutEffect(() => {
    voice = current;
  });
  return <VoiceLine v={current} />;
}
async function open(name: string) {
  await act(() => root.render(<Draft name={name} />));
}
beforeEach(() => {
  vi.useFakeTimers({ toFake: ["performance", "setTimeout", "clearTimeout"] });
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  vi.stubGlobal("location", { search: "" });
  page = new Document();
  vi.stubGlobal("document", page);
  vi.stubGlobal("window", Object.assign(new EventTarget(), { HTMLIFrameElement: class {} }));
  page.defaultView = window;
  root = createRoot(page.body as unknown as HTMLElement);
  vi.spyOn(Ear.prototype, "start").mockResolvedValue(undefined);
  vi.spyOn(Ear.prototype, "stop");
});
afterEach(async () => {
  await act(() => root.unmount());
  prefs.set(original);
  vi.useRealTimers();
  status.error = null;
  vi.restoreAllMocks();
  vi.clearAllMocks();
  vi.unstubAllGlobals();
});

const advance = (ms: number) => act(() => void vi.advanceTimersByTime(ms));

// Exercise the real speech gate, WAV encoding, cut and microphone cleanup.
function microphone() {
  vi.mocked(Ear.prototype.start).mockRestore();
  const track = { stop: vi.fn() };
  const stream = { getTracks: () => [track], getAudioTracks: () => [track] };
  type Frame = { inputBuffer: { getChannelData: () => Float32Array } };
  const node = { connect() {}, disconnect() {}, onaudioprocess: null as ((e: Frame) => void) | null };
  vi.stubGlobal("navigator", { mediaDevices: { getUserMedia: async () => stream } });
  vi.stubGlobal(
    "AudioContext",
    class {
      sampleRate = 16_000;
      createMediaStreamSource = () => node;
      createScriptProcessor = () => node;
      createGain = () => ({ gain: {}, connect() {} });
      close() {}
    },
  );
  function frames(count: number, level: number) {
    const samples = new Float32Array(1600).fill(level);
    for (let i = 0; i < count; i++) node.onaudioprocess?.({ inputBuffer: { getChannelData: () => samples } });
  }
  return { track, frames };
}

it.each(["en", "hi"] as const)(
  "warns quietly, stops at ten minutes and finishes in order (%s)",
  async (language) => {
    prefs.set({ ...original, language });
    const { frames, track } = microphone();
    const first = Promise.withResolvers<{ text: string }>();
    const last = Promise.withResolvers<{ text: string }>();
    call.mockReturnValueOnce(first.promise).mockReturnValueOnce(last.promise);
    await open("chat");
    await act(() => voice.dictate());
    await advance(120_000);
    expect(recording()).toBe(true);
    await act(() => {
      frames(4, 0.2);
      frames(15, 0);
    });
    expect(call).toHaveBeenCalledOnce();
    await advance(464_999);
    expect(voice.secondsLeft).toBeNull();
    await advance(1);
    const timer = () => page.body.find((el) => el.getAttribute("role") === "timer")[0];
    const warning = () => page.body.find((el) => el.getAttribute("aria-live") === "polite")[0]?.textContent;
    expect(timer()?.textContent).toContain("0:15");
    expect(warning()).toBe("");
    await advance(5000);
    expect(warning()).toBe(
      language === "hi" ? "10 सेकंड में माइक बंद हो जाएगा।" : "Dictation will stop in 10 seconds.",
    );
    await advance(9999);
    expect(timer()?.textContent).toContain("0:01");
    expect(track.stop).not.toHaveBeenCalled();
    await act(() => frames(3, 0.3));
    await advance(1);
    expect(track.stop).toHaveBeenCalledOnce();
    expect(recording()).toBe(false);
    expect(timer()).toBeUndefined();
    expect(toast).toHaveBeenCalledExactlyOnceWith(
      language === "hi"
        ? "10 मिनट बाद माइक बंद हो गया। अपना ड्राफ़्ट जाँचें।"
        : "Dictation stopped after 10 minutes. Review your draft.",
    );
    expect(voice.mode).toBeNull();
    expect(voice.stage).toBe("writing");
    expect(call).toHaveBeenCalledOnce();
    await act(async () => first.resolve({ text: " First " }));
    expect(call.mock.calls.map(([op, input]) => [op, input.language])).toEqual([
      ["voice.hear", language],
      ["voice.hear", language],
    ]);
    expect(voice.stage).toBe("writing");
    await act(async () => last.resolve({ text: "आखिरी शब्द" }));
    expect(add.mock.calls).toEqual([
      ["chat", "First"],
      ["chat", "आखिरी शब्द"],
    ]);
    expect(voice.stage).toBe("off");
    expect(vi.getTimerCount()).toBe(0);
  },
);

it("starts the clock only after permission and retires timers on stop, restart, switch and unmount", async () => {
  const pending = Promise.withResolvers<void>();
  vi.mocked(Ear.prototype.start).mockReturnValueOnce(pending.promise);
  await open("first");
  await act(() => voice.dictate());
  await advance(600_000);
  expect(voice.mode).toBe("dictate");
  await act(async () => pending.resolve());
  await advance(590_000);
  expect(voice.secondsLeft).toBe(10);
  await act(() => voice.dictate());
  expect(vi.getTimerCount()).toBe(0);
  await act(() => voice.dictate());
  await advance(10_000);
  expect(voice.mode).toBe("dictate");
  expect(voice.secondsLeft).toBeNull();
  await advance(580_000);
  await open("second");
  expect(vi.getTimerCount()).toBe(0);
  expect(voice.secondsLeft).toBeNull();
  await act(() => voice.dictate());
  await advance(10_000);
  expect(voice.mode).toBe("dictate");
  await act(() => root.render(null));
  expect(vi.getTimerCount()).toBe(0);
  expect(Ear.prototype.stop).toHaveBeenCalledTimes(3);
  expect(toast).not.toHaveBeenCalled();
  expect(call).not.toHaveBeenCalled();
});

it("stops on the next frame if a background window delays the timer", async () => {
  const { frames, track } = microphone();
  await open("first");
  await act(() => voice.dictate());
  vi.spyOn(performance, "now").mockReturnValue(601_000);
  await act(() => frames(3, 0.2));
  expect(track.stop).toHaveBeenCalledOnce();
  expect(voice.stage).toBe("off");
  expect(vi.getTimerCount()).toBe(0);
  expect(call).not.toHaveBeenCalled();
});

it("releases a late permission grant without arming a timer for the wrong chat", async () => {
  const pending = Promise.withResolvers<void>();
  vi.mocked(Ear.prototype.start).mockReturnValueOnce(pending.promise);
  await open("first");
  await act(() => voice.dictate());
  const old = vi.mocked(Ear.prototype.start).mock.contexts[0] as Ear;
  await open("second");
  await act(() => voice.dictate());
  await advance(100_000);
  await act(async () => pending.resolve());
  expect(vi.mocked(Ear.prototype.stop).mock.contexts).toEqual([old, old]);
  expect(vi.getTimerCount()).toBe(1);
  await advance(500_000);
  expect(voice.mode).toBeNull();
  expect(vi.getTimerCount()).toBe(0);
  expect(call).not.toHaveBeenCalled();
});

it("keeps delayed speech and the writing indicator with their draft without reviving a stopped mic", async () => {
  const pending = Promise.withResolvers<{ text: string }>();
  call.mockReturnValueOnce(pending.promise);
  await open("first");
  await act(() => voice.dictate());
  const ear = vi.mocked(Ear.prototype.start).mock.contexts[0] as Ear;
  expect(voice.mode).toBe("dictate");
  await act(async () => {
    ear.onUtterance(wav([new Float32Array(4000)]), performance.now());
    await new Promise<void>((resolve) => setImmediate(resolve));
  });
  expect(voice.stage).toBe("writing");
  expect(call).toHaveBeenCalledWith(
    "voice.hear",
    expect.objectContaining({
      expected_listen: "this_computer",
      expected_keep: false,
    }),
  );
  await open("second");
  expect(ear.stop).toHaveBeenCalledOnce();
  expect(voice.stage).toBe("off");
  await open("first");
  expect(voice.mode).toBeNull();
  expect(voice.stage).toBe("writing");
  await open("second");
  await act(async () => pending.resolve({ text: "Draft only" }));
  expect(add.mock.calls).toEqual([["first", "Draft only"]]);
  await open("first");
  expect(voice.stage).toBe("off");
  expect(Ear.prototype.start).toHaveBeenCalledOnce();
});

it("does not start capture on stale privacy settings and clears an input failure on retry", async () => {
  status.error = new Error("Offline");
  await open("first");
  await act(() => voice.dictate());
  expect(Ear.prototype.start).not.toHaveBeenCalled();
  status.error = null;
  vi.mocked(Ear.prototype.start).mockRejectedValueOnce(new Error("Unavailable"));
  await act(() => voice.dictate());
  expect(voice.problem).toBe("Check microphone");
  expect(voice.stage).toBe("off");
  await act(() => voice.dictate());
  expect(voice.problem).toBeNull();
  expect(voice.stage).toBe("listening");
  await act(() => voice.dictate());
  expect(voice.stage).toBe("off");
  expect(call).not.toHaveBeenCalled();
});
