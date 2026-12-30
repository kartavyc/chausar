import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { NoticesPoll } from "@/features/home/notices-poll";
import { browserNotice } from "@/features/home/notice-delivery";
import { Document } from "./fake-dom";

const defaults = {
  desktopNotices: true,
  noticePreviews: false,
  noticeSound: false,
  finishedSound: true,
  noticesMutedUntil: 0,
};
const settings = { ...defaults };
const engine = { call: vi.fn() };
const open = vi.fn();
let online = true;
let fetching = false;
let quiet = false;
let missing = false;
let root: Root;
let lines: ReturnType<typeof line>[] = [];

vi.mock("@/kit/prefs", () => ({ prefs: { get: () => settings } }));
vi.mock("@/kit", () => ({
  prefs: {},
  toast: vi.fn(),
  useStore: (_: unknown, pick: (s: typeof settings) => unknown) => pick(settings),
}));
vi.mock("@/i18n", () => ({ language: () => "en", t: (s: string) => s }));
vi.mock("@/i18n/said", () => ({ said: (s: string) => s }));
vi.mock("@/features/home/notice-open", () => ({ clickFor: vi.fn(), useOpenNotice: () => open }));
vi.mock("@/engine", () => ({
  useHas: () => true,
  useStatus: () => ({ state: online ? "online" : "offline" }),
  useEngine: () => engine,
  useWorkspace: () => ({ id: "shop" }),
  useOp: () => ({ isSuccess: true, data: [{ id: "shop", state: "active" }] }),
}));
vi.mock("@tanstack/react-query", () => ({
  useQueries: () => [
    {
      isSuccess: !missing,
      isFetching: fetching,
      data: { workspace_id: "shop", quiet, list: lines },
    },
  ],
}));

function line(kind: string, ...things: string[]) {
  return { kind, key: kind, title: "Sample shop", body: "Sample order", things };
}

const shown: LocalNotice[] = [];
class LocalNotice {
  static permission = "granted";
  static requestPermission = vi.fn();
  close = vi.fn();
  onclick?: () => void;
  constructor(
    public title: string,
    public options: NotificationOptions,
  ) {
    shown.push(this);
  }
}
const refresh = () => act(async () => root.render(<NoticesPoll />));

beforeEach(() => {
  const doc = Object.assign(new Document(), { hasFocus: () => false });
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  vi.stubGlobal("window", { HTMLIFrameElement: class {}, Notification: LocalNotice });
  vi.stubGlobal("document", doc);
  vi.stubGlobal("Notification", LocalNotice);
  doc.defaultView = window;
  root = createRoot(doc.body as never);
  Object.assign(settings, defaults);
  LocalNotice.permission = "granted";
  shown.length = 0;
  online = true;
  missing = fetching = quiet = false;
  lines = [];
});

afterEach(async () => {
  await act(() => root.unmount());
  vi.unstubAllGlobals();
  expect(LocalNotice.requestPermission).not.toHaveBeenCalled();
});

it("requests sound by eligible status even with previews hidden and groups a burst once", async () => {
  lines = [line("agent_done", "old")];
  await refresh();
  expect(shown).toHaveLength(0);
  lines = [line("agent_done", "old", "one", "two"), line("agent_help", "question")];
  await refresh();
  expect(shown.map((note) => [note.title, note.options.body, note.options.silent])).toEqual([
    ["Chausar", "Open Chausar to see the update.", false],
    ["Chausar", "Open Chausar to see the update.", true],
  ]);
  settings.noticePreviews = settings.noticeSound = true;
  settings.finishedSound = false;
  await refresh();
  expect(shown[0]!.close).toHaveBeenCalledOnce();
  lines = [line("agent_done", "two", "three"), line("agent_help", "help")];
  await refresh();
  expect(shown.slice(2).map((note) => [note.options.body, note.options.silent])).toEqual([
    ["Sample order", true],
    ["Sample order", false],
  ]);
});

it("waits for eligible work after quiet hours or a pause and never replays a settled revision on reconnect", async () => {
  missing = true;
  await refresh();
  missing = false;
  lines = [line("agent_done", "already-open")];
  await refresh();
  quiet = true;
  lines = [line("agent_done", "settled-in-quiet", "still-open")];
  await refresh();
  settings.noticesMutedUntil = Date.now() + 60000;
  quiet = false;
  lines = [line("agent_done", "still-open")];
  await refresh();
  expect(shown).toHaveLength(0);
  settings.noticesMutedUntil = 0;
  await refresh();
  expect(shown).toHaveLength(1);
  online = false;
  await refresh();
  expect(shown[0]!.close).toHaveBeenCalledOnce();
  online = fetching = true;
  lines = [line("agent_done", "stale")];
  await refresh();
  fetching = false;
  lines = [line("agent_done", "still-open")];
  await refresh();
  expect(shown).toHaveLength(1);
  lines = [line("agent_done", "new")];
  await refresh();
  expect(shown).toHaveLength(2);
});

it("keeps one pending briefing through a refresh but discards a stale claim after disconnect", async () => {
  const first = Promise.withResolvers<{ shown: boolean }>();
  const next = Promise.withResolvers<{ shown: boolean }>();
  engine.call.mockReset().mockReturnValueOnce(first.promise).mockReturnValueOnce(next.promise);
  lines = [line("briefing", "first")];
  await refresh();
  fetching = true;
  await refresh();
  await act(() => first.resolve({ shown: true }));
  expect(shown).toHaveLength(1);
  fetching = false;
  await refresh();
  expect(engine.call).toHaveBeenCalledTimes(1);
  lines = [line("briefing", "next")];
  await refresh();
  online = false;
  await refresh();
  await act(() => next.resolve({ shown: true }));
  expect(engine.call).toHaveBeenCalledTimes(2);
  expect(shown).toHaveLength(1);
});

it("does not queue disabled work for a later sound, even when quiet hours also apply", async () => {
  await refresh();
  settings.desktopNotices = false;
  quiet = true;
  lines = [line("agent_done", "disabled")];
  await refresh();
  settings.desktopNotices = true;
  quiet = false;
  await refresh();
  expect(shown).toHaveLength(0);
  lines = [line("agent_done", "disabled", "fresh")];
  await refresh();
  expect(shown).toHaveLength(1);
});

it("fails quiet on revocation, a desktop shell, disabled notices or a browser that refuses delivery", () => {
  const send = () => browserNotice("Sample", "Only here", "test", "agent_done");
  LocalNotice.permission = "denied";
  expect(send()).toBeUndefined();
  LocalNotice.permission = "granted";
  settings.desktopNotices = false;
  expect(send()).toBeUndefined();
  settings.desktopNotices = true;
  Object.assign(window, { __TAURI__: {} });
  expect(send()).toBeUndefined();
  Reflect.deleteProperty(window, "__TAURI__");
  vi.stubGlobal(
    "Notification",
    class {
      static permission = "granted";
      constructor() {
        throw new Error("Unavailable");
      }
    },
  );
  expect(send()).toBeUndefined();
  expect(shown).toHaveLength(0);
});

it("retires the old grouped click when another device answers one question without replaying the other", async () => {
  await refresh();
  lines = [line("agent_help", "main", "side"), line("needs_you", "file")];
  await refresh();
  expect(shown).toHaveLength(2);
  const group = shown[0]!;
  lines = [line("agent_help", "side"), line("needs_you", "file")];
  await refresh();
  expect(group.close).toHaveBeenCalledOnce();
  expect(shown[1]!.close).not.toHaveBeenCalled();
  expect(shown).toHaveLength(2);
  group.onclick!();
  expect(open).not.toHaveBeenCalled();
  lines = [line("agent_help", "side", "new")];
  await refresh();
  expect(shown).toHaveLength(3);
  expect(shown[1]!.close).toHaveBeenCalledOnce();
});
