import { act, useSyncExternalStore } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { Status } from "@/engine";
import { servers, windowComputer } from "@/engine/servers";
import type { PasskeyCall } from "@/features/account/passkey-attempt";
import { AccountPasskeys } from "@/features/account/passkeys";
import { prefs } from "@/kit/prefs";
import { dispatch, Document } from "./fake-dom";

const { confirm, toast } = vi.hoisted(() => ({ confirm: vi.fn(), toast: vi.fn() }));
vi.mock("@/kit", async (original) => ({
  ...(await original<typeof import("@/kit")>()),
  confirm,
  toast,
}));
vi.mock("@/engine", () => ({
  useCurrentServer: () => local,
  useEngine: () => engine,
  useStatus: () => useSyncExternalStore(engine.onStatus, engine.getStatus),
}));

const local = { id: "desktop", url: "http://127.0.0.1:4680", name: "This computer", token: "synthetic" };
const remote = { id: "remote", url: "https://10.1.2.3", name: "Another computer", token: "paired" };
const setup = {
  account_id: "fixture-account",
  session: "fixture-session",
  keys: [
    { id: "key-a", label: "Security key", created_at: 1 },
    { id: "key-b", label: "Security key", created_at: 2 },
  ],
  email_proof: false,
  can_sign_in: false,
  limit: 2,
};
const oldPrefs = prefs.get();
const refresh = vi.fn();
const native = vi.fn<PasskeyCall>();
const listeners = new Set<() => void>();
let status: Status;
const engine = {
  getStatus: () => status,
  onStatus(listener: () => void) {
    listeners.add(listener);
    return () => listeners.delete(listener);
  },
  checkConnection: vi.fn<() => Promise<number | null>>(),
};
let document: Document;
let root: ReturnType<typeof createRoot>;

function connect(next: Status = { state: "online", version: "fixture" }) {
  status = next;
  for (const listener of listeners) listener();
}

beforeEach(() => {
  status = { state: "connecting", since: null, attempt: 0 };
  engine.checkConnection.mockReset().mockResolvedValue(1);
  confirm.mockReset().mockResolvedValue(true);
  toast.mockReset();
  refresh.mockReset();
  native.mockReset().mockImplementation(async (request) => {
    switch (request.action) {
      case "setup":
        return { state: "setup", setup };
      case "start":
        return { state: "started", browser: false };
      case "cancel":
        return { state: "cancelled" };
      case "finish":
        return { state: "complete", mode: "remove" };
    }
  });
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  document = new Document();
  vi.stubGlobal("document", document);
  vi.stubGlobal(
    "window",
    Object.assign(new EventTarget(), {
      HTMLIFrameElement: class {},
      location: new URL("http://tauri.localhost"),
      __CHAUSAR__: { ...local, platform: "desktop" },
      __TAURI__: {
        core: {
          invoke: (_command: string, args: { request: Parameters<PasskeyCall>[0] }) => native(args.request),
        },
      },
    }),
  );
  document.defaultView = window;
  servers.set({ servers: [local, remote], current: local.id });
  root = createRoot(document.body as never);
});

afterEach(async () => {
  await act(async () => root.unmount());
  prefs.set(oldPrefs);
  windowComputer.set({});
  vi.unstubAllGlobals();
});

function show(emailConfigured = true) {
  return act(async () =>
    root.render(
      <AccountPasskeys
        accountId={setup.account_id}
        emailConfigured={emailConfigured}
        busy={false}
        refresh={refresh}
      />,
    ),
  );
}

const removeButtons = () =>
  document.body.find(
    (element) => element.tagName === "BUTTON" && element.getAttribute("aria-label") !== null,
  );
const clickRemove = (index: number) =>
  act(async () => void dispatch(document.body, removeButtons()[index]!, "click", { button: 0 }));
const connecting = { state: "connecting", since: 1, attempt: 1 } as const;
const actions = () =>
  native.mock.calls.map(([request]) => request.action).filter((action) => action !== "setup");

it.each(["disconnect", "server switch"])(
  "requires a fresh click after a %s while Start is pending",
  async (reason) => {
    await show();
    expect(native).not.toHaveBeenCalled();
    await act(async () => connect({ state: "denied", message: "fixture" }));
    expect(native).not.toHaveBeenCalled();
    await act(async () => connect());
    expect(removeButtons()).toHaveLength(2);

    const pending = Promise.withResolvers<Awaited<ReturnType<PasskeyCall>>>();
    native.mockImplementationOnce(() => pending.promise);
    await clickRemove(0);
    expect(actions()).toEqual(["start"]);
    const started = native.mock.lastCall?.[0];
    if (started?.action !== "start") throw new Error("Expected Start");
    await act(async () => {
      if (reason === "disconnect") {
        connect(connecting);
        connect();
      } else {
        windowComputer.set({ selected: remote });
      }
    });
    expect(actions()).toEqual(["start", "cancel"]);
    expect(native).toHaveBeenCalledWith({ action: "cancel", attempt: started.attempt });
    await act(async () => pending.resolve({ state: "started", browser: true }));
    expect(refresh).not.toHaveBeenCalled();
    expect(toast).not.toHaveBeenCalled();
    await act(async () => windowComputer.set({}));
    await clickRemove(1);
    expect(actions()).toEqual(["start", "cancel", "start", "finish"]);
    expect(native).toHaveBeenCalledWith({
      action: "start",
      attempt: expect.any(String),
      intent: { mode: "remove", account_id: setup.account_id, session: setup.session, id: "key-b" },
    });
    expect(refresh).toHaveBeenCalledOnce();
  },
);

it("drops old confirmations and blocks passkey actions on a different computer", async () => {
  connect();
  await show();
  const answer = Promise.withResolvers<boolean>();
  confirm.mockReturnValueOnce(answer.promise);
  await clickRemove(0);
  await act(async () => {
    windowComputer.set({ selected: remote });
    windowComputer.set({});
    answer.resolve(true);
  });
  expect(actions()).toEqual([]);

  await act(async () => windowComputer.set({ selected: remote }));
  await clickRemove(1);
  expect(actions()).toEqual([]);
  await show();
  expect(removeButtons()).toHaveLength(0);
});

it("ignores a finish reply from the previous connection", async () => {
  connect();
  await show();
  const pending = Promise.withResolvers<Awaited<ReturnType<PasskeyCall>>>();
  native.mockResolvedValueOnce({ state: "started", browser: false }).mockReturnValueOnce(pending.promise);
  await clickRemove(0);
  expect(actions()).toEqual(["start", "finish"]);

  const finishing = native.mock.lastCall?.[0];
  if (finishing?.action !== "finish") throw new Error("Expected Finish");
  await act(async () => windowComputer.set({ selected: remote }));
  expect(actions()).toEqual(["start", "finish", "cancel"]);
  expect(native).toHaveBeenLastCalledWith({ action: "cancel", attempt: finishing.attempt });
  await act(async () => {
    windowComputer.set({});
    pending.resolve({ state: "complete", mode: "remove" });
  });
  expect(refresh).not.toHaveBeenCalled();
  expect(toast).not.toHaveBeenCalled();
  expect(removeButtons()).toHaveLength(2);
});

it("shows configuration-aware recovery and gives same-label passkeys distinct removal names", async () => {
  connect();
  await show();
  expect(document.body.textContent).toContain("sign in with a new email code");
  expect(document.body.textContent).toContain("Remove a passkey before adding another.");
  expect(removeButtons().map((button) => button.getAttribute("aria-label"))).toEqual([
    "Remove passkey 1 (Security key)",
    "Remove passkey 2 (Security key)",
  ]);
  await show(false);
  expect(document.body.textContent).toContain("Set up email sign-in to recover access");
  expect(document.body.textContent).not.toContain("sign in with a new email code");
  prefs.set({ ...oldPrefs, language: "hi" });
  await show(false);
  expect(document.body.textContent).toContain("ईमेल से साइन इन की सेटिंग करें");
  expect(removeButtons().map((button) => button.getAttribute("aria-label"))).toEqual([
    "पासकी 1 (Security key) हटाएँ",
    "पासकी 2 (Security key) हटाएँ",
  ]);
});
