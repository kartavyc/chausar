import { readFileSync } from "node:fs";
import { act, type ComponentProps, type ReactNode, StrictMode } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { Connection, InboxMessage, OpName } from "@/contracts";
import { asError, EngineError } from "@/engine/client";
import { VoiceNote, voiceNoteRecord } from "@/features/inbox/voice-note";
import { voiceNoteBlob } from "@/features/inbox/voice-note-audio";
import { voiceNoteHi } from "@/features/inbox/voice-note-hi";
import { usableBot, VoiceNoteSettings } from "@/features/inbox/voice-note-settings";
import { prefs } from "@/kit/prefs";
import { dispatch, Document, type Element } from "./fake-dom";

const engine = vi.hoisted(() => ({
  owner: true as boolean | undefined,
  workspace: "one",
  missing: new Set<string>(),
  answers: {} as Record<string, unknown>,
  actions: {} as Record<string, { mutate: (input: unknown) => void; error?: unknown }>,
  sent: [] as [string, unknown][],
  call: vi.fn(),
  refetch: vi.fn(),
}));
vi.mock("@/engine", () => ({
  asError,
  EngineError,
  useCall: () => engine.call,
  useHasAll: (ops: OpName[]) => ops.every((op) => !engine.missing.has(op)),
  useWorkspace: () => ({ id: engine.workspace }),
  useOp: (op: string, _: unknown, opts?: { enabled?: boolean }) => ({
    data: opts?.enabled === false ? undefined : engine.answers[op],
    error: null,
    isError: false,
    isFetching: false,
    refetch: engine.refetch,
  }),
  useAction: (op: string) => ({
    mutate: (input: unknown) => void engine.sent.push([op, input]),
    isPending: false,
    isSuccess: false,
    error: engine.actions[op]?.error ?? null,
  }),
}));
vi.mock("@/shell/role", () => ({ useOwner: () => engine.owner }));
vi.mock("@/features/inbox/filters", () => ({ accountName: (c: Connection) => c.label }));
vi.mock("@/features/chat/voice-model", () => ({ VoiceModel: () => <button>Get the model</button> }));
vi.mock("@/kit", () => ({
  Button: ({ children, onClick, busy }: ComponentProps<"button"> & { busy?: boolean }) => (
    <button onClick={onClick} disabled={busy}>
      {children}
    </button>
  ),
  ErrorNote: ({ error }: { error: EngineError }) => <p role="alert">{error.message}</p>,
  Switch: ({
    label,
    hint,
    checked,
    onChange,
  }: {
    label: string;
    hint?: ReactNode;
    checked: boolean;
    onChange: (v: boolean) => void;
  }) => (
    <div>
      <button role="switch" aria-checked={checked} onClick={() => onChange(!checked)}>
        {label}
      </button>
      {hint}
    </div>
  ),
}));

const OGG = "OggS synthetic voice note";
const file = { name: "voice-note.ogg", mime: "audio/ogg", base64: btoa(OGG) };
const original = prefs.get();
let page: Document;
let root: Root;
let made: Blob[];
let revoked: string[];

beforeEach(() => {
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  page = new Document();
  vi.stubGlobal("document", page);
  vi.stubGlobal("window", Object.assign(new EventTarget(), { HTMLIFrameElement: class {} }));
  page.defaultView = window;
  root = createRoot(page.body as unknown as HTMLElement);
  made = [];
  revoked = [];
  vi.spyOn(URL, "createObjectURL").mockImplementation((b) => `blob:${made.push(b as Blob)}`);
  vi.spyOn(URL, "revokeObjectURL").mockImplementation((url) => void revoked.push(url));
  Object.assign(engine, {
    owner: true,
    workspace: "one",
    missing: new Set(),
    answers: {},
    actions: {},
    sent: [],
  });
  engine.call.mockReset().mockResolvedValue(file);
});

afterEach(async () => {
  await act(() => root.unmount());
  prefs.set(original);
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

const show = (view: ReactNode) => act(() => root.render(view));
const text = () => page.body.textContent;
const find = (tag: string) => page.body.find((e) => e.tagName === tag) as Element[];
const buttons = () => find("BUTTON").map((b) => b.textContent);
async function click(label: string) {
  const target = find("BUTTON").find((b) => b.textContent === label);
  if (!target || target.getAttribute("disabled") !== null) throw new Error(`No enabled button: ${label}`);
  await act(() => void dispatch(page.body, target, "click"));
}

const message = (note: Record<string, unknown> | undefined, id = "msg_one", direction = "in") =>
  ({ id, direction, meta: note ? { voice_note: note } : null }) as unknown as InboxMessage;
const saved = { state: "written_down", sha256: "a".repeat(64) };
const failed = { state: "file_only", reason: "failed", sha256: "a".repeat(64) };
const note = (m = message(saved)) => <VoiceNote message={m} connectionId="con_bot" />;

it("adds nothing to a message the engine did not record as an incoming voice note", async () => {
  expect(voiceNoteRecord(message(undefined))).toBeUndefined();
  expect(voiceNoteRecord(message(saved, "m", "out"))).toBeUndefined();
  expect(voiceNoteRecord(message({ state: "invented" }))).toBeUndefined();
  await show(note(message(undefined)));
  expect(text()).toBe("");
});

it("says where a note stands, without claiming a file or words that are not there", async () => {
  await show(note(message({ state: "waiting" })));
  expect(text()).toContain("Waiting to be written down");
  expect(text()).not.toContain("not saved here");
  expect(buttons()).toEqual([]);

  await show(note());
  expect(text()).toContain("Written down from a voice note");
  expect(buttons()).toEqual(["Listen to voice note"]);

  await show(note(message({ state: "file_only", reason: "not_fetched" })));
  expect(text()).toContain("could not be fetched from Telegram");
  expect(text()).toContain("The recording is not saved here.");
  expect(buttons()).toEqual(["Try writing it down again"]);

  await show(note(message({ ...failed, problem: "The recognizer stopped." })));
  expect(text()).toContain("did not finish. The recognizer stopped.");

  prefs.set({ ...original, language: "hi" });
  await show(note(message({ ...failed, reason: "no_words" })));
  expect(text()).toContain("वॉइस नोट लिखा नहीं गया। कोई शब्द सुनाई नहीं दिया।");
  expect(buttons()).toEqual(["वॉइस नोट सुनें", "इसे फिर से लिखने की कोशिश करें"]);
});

it("keeps the recording and another try for the owner", async () => {
  for (const owner of [false, undefined]) {
    engine.owner = owner;
    await show(note(message(failed)));
    expect(text()).toContain("Voice note not written down.");
    expect(buttons()).toEqual([]);
  }
  engine.owner = true;
  engine.missing.add("inbox.voice_note_audio");
  await show(note(message(failed)));
  expect(buttons()).toEqual([]);
  expect(engine.call).not.toHaveBeenCalled();
});

it("fetches only when asked, and lets go of the address when the player is closed", async () => {
  await show(<StrictMode>{note()}</StrictMode>);
  expect(engine.call).not.toHaveBeenCalled();
  await click("Listen to voice note");
  expect(engine.call).toHaveBeenCalledWith(
    "inbox.voice_note_audio",
    { id: "msg_one" },
    expect.any(AbortSignal),
  );
  expect(find("AUDIO")[0]!.getAttribute("src")).toBe("blob:1");
  expect(made[0]!.type).toBe("audio/ogg");
  expect(await made[0]!.text()).toBe(OGG);
  expect(revoked).toEqual([]);
  await click("Close recording");
  expect(revoked).toEqual(["blob:1"]);
  expect(find("AUDIO")).toEqual([]);
  await click("Listen to voice note");
  expect(find("AUDIO")[0]!.getAttribute("src")).toBe("blob:2");
});

it.each([
  ["another message", () => show(note(message(saved, "msg_two")))],
  ["a changed file", () => show(note(message({ ...saved, sha256: "b".repeat(64) })))],
  [
    "another workspace",
    () => {
      engine.workspace = "two";
      return show(note());
    },
  ],
  [
    "the owner's access ending",
    () => {
      engine.owner = false;
      return show(note());
    },
  ],
  ["leaving the screen", () => show(<p>Elsewhere</p>)],
])("releases the recording on %s", async (_, change) => {
  await show(note());
  await click("Listen to voice note");
  await change();
  expect(revoked).toEqual(["blob:1"]);
  expect(find("AUDIO")).toEqual([]);
});

it("makes no address for a recording that arrives after the message has gone", async () => {
  const late = Promise.withResolvers<typeof file>();
  let signal: AbortSignal | undefined;
  engine.call.mockImplementation((_op, _input, s: AbortSignal) => {
    signal = s;
    return late.promise;
  });
  await show(note());
  await click("Listen to voice note");
  await show(<p>Elsewhere</p>);
  expect(signal?.aborted).toBe(true);
  await act(async () => late.resolve(file));
  expect(made).toEqual([]);
});

it("can ask again after a failed fetch", async () => {
  engine.call.mockRejectedValueOnce(
    new EngineError({ code: "not_found", message: "This voice note's file is not on this computer." }),
  );
  await show(note());
  await click("Listen to voice note");
  expect(text()).toContain("file is not on this computer");
  await click("Listen to voice note");
  expect(text()).not.toContain("file is not on this computer");
  expect(find("AUDIO")).toHaveLength(1);
});

it("offers to save a recording the window cannot play", async () => {
  await show(note());
  await click("Listen to voice note");
  const audio = find("AUDIO")[0]!;
  await act(() => void dispatch(audio, audio, "error"));
  const link = find("A")[0]!;
  expect([link.getAttribute("href"), link.getAttribute("download")]).toEqual(["blob:1", "voice-note.ogg"]);
});

it("only makes sound of the bytes, whatever type came with the message", () => {
  expect(voiceNoteBlob({ ...file, mime: "text/html" }).type).toBe("audio/ogg");
  expect(voiceNoteBlob({ ...file, mime: "audio/mpeg" }).type).toBe("audio/mpeg");
  expect(() => voiceNoteBlob({ ...file, base64: "%%%" })).toThrow("could not be opened");
  expect(() => voiceNoteBlob({ ...file, base64: "A".repeat(28 * 1024 * 1024) })).toThrow(
    "could not be opened",
  );
});

it("tries again only where another try can end differently", async () => {
  await show(note(message(failed)));
  await click("Try writing it down again");
  expect(engine.sent).toEqual([["inbox.voice_note_retry", { id: "msg_one" }]]);

  for (const reason of ["too_long", "too_large"]) {
    await show(note(message({ ...failed, reason })));
    expect(buttons()).toEqual(["Listen to voice note"]);
  }
  for (const [reason, able] of [
    ["no_converter", "can_convert"],
    ["no_recognizer", "can_write_down"],
  ] as const) {
    engine.answers["inbox.voice_notes"] = { write_down: true, [able]: false };
    await show(note(message({ ...failed, reason })));
    expect(buttons()).toEqual(["Listen to voice note"]);
    engine.answers["inbox.voice_notes"] = { write_down: true, [able]: true };
    await show(note(message({ ...failed, reason })));
    expect(buttons()).toContain("Try writing it down again");
  }
});

it("says where to look when the engine refuses another try", async () => {
  engine.actions["inbox.voice_note_retry"] = {
    mutate: () => {},
    error: new EngineError({
      code: "not_allowed_now",
      message: "Writing down voice notes is off for the account that received this one.",
    }),
  };
  await show(note(message(failed)));
  expect(text()).toContain("is off for the account");
  expect(text()).toContain("Check voice notes for this bot in Inbox settings.");
});

const bot = (over: Partial<Connection> = {}) =>
  ({
    id: "con_bot",
    connector: "telegram",
    label: "Shop bot",
    state: "ready",
    account: { id: "42", name: "Shop bot" },
    orphaned: false,
    ...over,
  }) as Connection;
const able = { write_down: false, can_convert: true, can_write_down: true };
function settings(bots: Connection[], answer: object = able) {
  engine.answers = {
    "connections.list": bots,
    "inbox.voice_notes": answer,
    "voice.local_status": { ready: true, hindi: true, missing: [] },
    "content.capabilities": { ffmpeg: { path: "/fictional/ffmpeg" }, items: [] },
  };
  return show(<VoiceNoteSettings />);
}

it("is off until the owner turns it on for one bot, after saying what happens to the audio", async () => {
  await settings([bot(), bot({ id: "con_mail", connector: "mail", label: "Mail" })]);
  expect(text()).toContain("without sending the audio to a speech service");
  expect(text()).toContain("your team and agents can read them");
  expect(find("BUTTON")).toHaveLength(1);
  expect(find("BUTTON")[0]!.getAttribute("aria-checked")).toBe("false");
  expect(engine.sent).toEqual([]);
  await click("Write down voice notes for Shop bot");
  expect(engine.sent).toEqual([["inbox.voice_notes_set", { connection_id: "con_bot", write_down: true }]]);
  // Nothing is shown as on until the engine says so.
  expect(find("BUTTON")[0]!.getAttribute("aria-checked")).toBe("false");
});

it("shows nothing to a teammate or without a Telegram bot", async () => {
  await settings([bot({ connector: "mail" }), bot({ state: "removed" })]);
  expect(text()).toBe("");
  engine.owner = false;
  await settings([bot()]);
  expect(text()).toBe("");
});

it("says plainly when voice notes would be kept but not written down", async () => {
  await settings([bot()], { ...able, can_convert: false });
  expect(text()).toContain("cannot convert Telegram audio yet");
  await settings([bot()], { ...able, can_write_down: false });
  expect(text()).toContain("no speech recognizer");

  await settings([bot()]);
  expect(text()).not.toContain("not written down");
  engine.answers["content.capabilities"] = { ffmpeg: null, items: [] };
  await show(<VoiceNoteSettings />);
  expect(text()).toContain("Writing down is not ready.");
  expect(text()).toContain("FFmpeg");
  engine.answers["voice.local_status"] = {
    ready: false,
    hindi: false,
    missing: [
      {
        what: "The speech model is not on this computer yet.",
        step: "Download it once.",
        fix_op: "content.tool_install",
        fix_input: { name: "model:whisper-base" },
      },
    ],
  };
  await show(<VoiceNoteSettings />);
  expect(text()).toContain("Writing down is not ready.");
  expect(buttons()).toContain("Get the model");
});

it("lets an earlier yes be taken back from a signed-out bot", async () => {
  expect(usableBot(bot({ state: "needs_attention" }))).toBe(true);
  for (const over of [{ state: "expired" as const }, { orphaned: true }, { account: null }])
    expect(usableBot(bot(over))).toBe(false);
  await settings([bot({ state: "expired" })]);
  await click("Keep off for Shop bot");
  expect(engine.sent).toEqual([["inbox.voice_notes_set", { connection_id: "con_bot", write_down: false }]]);
});

it("has Hindi for every sentence of its own", () => {
  const words = ["voice-note.tsx", "voice-note-settings.tsx", "voice-note-audio.ts"].flatMap((name) => {
    const source = readFileSync(new URL(`../../src/features/inbox/${name}`, import.meta.url), "utf8");
    return [...source.matchAll(/\bt\(\s*"([^"]+)"/g)].map((m) => m[1]!);
  });
  expect(words.length).toBeGreaterThan(30);
  prefs.set({ ...original, language: "hi" });
  // The one borrowed from chat is already there.
  const borrowed = "For now, Chausar’s on-device transcription supports English only.";
  expect(words.filter((w) => w !== borrowed && !(w in voiceNoteHi))).toEqual([]);
  expect(Object.keys(voiceNoteHi).filter((k) => !words.includes(k))).toEqual([]);
});
