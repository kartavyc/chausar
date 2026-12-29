import { act, useLayoutEffect } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { useVoice } from "@/features/chat/talk";
import { Ear, wav } from "@/features/chat/voice";
import { Document } from "./fake-dom";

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
vi.mock("@/features/chat/voice-setup", () => ({}));
vi.mock("@/features/chat/voice-input", () => ({
  selectedInput: () => "",
  inputError: () => "Check microphone",
}));

let voice: ReturnType<typeof useVoice>;
let root: Root;
const add = vi.fn();
function Draft({ name }: { name: string }) {
  const current = useVoice({ draftKey: name, add: (text) => add(name, text) });
  useLayoutEffect(() => {
    voice = current;
  });
  return null;
}
async function open(name: string) {
  await act(() => root.render(<Draft name={name} />));
}
beforeEach(() => {
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  const page = new Document();
  vi.stubGlobal("document", page);
  vi.stubGlobal("window", Object.assign(new EventTarget(), { HTMLIFrameElement: class {} }));
  page.defaultView = window;
  root = createRoot(page.body as unknown as HTMLElement);
  vi.spyOn(Ear.prototype, "start").mockResolvedValue(undefined);
  vi.spyOn(Ear.prototype, "stop").mockImplementation(() => {});
});
afterEach(async () => {
  await act(() => root.unmount());
  status.error = null;
  vi.restoreAllMocks();
  vi.clearAllMocks();
  vi.unstubAllGlobals();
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
