import { act, StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, expect, it, vi } from "vitest";
import type { Event as EngineEvent, Me } from "@/contracts";
import { BrowserContacts, SavedSignins, SigninForm } from "@/features/browser/saved-signins";
import {
  localSigninOwner,
  savedSigninsSession,
  signinOrigin,
  type InvokeSignins,
  type VaultSection,
} from "@/features/browser/saved-signins-session";
import { SigninImport } from "@/features/browser/signin-import";
import { prefs } from "@/kit/prefs";
import { dispatch, Document, type Element } from "./fake-dom";

const context = vi.hoisted(() => {
  const status = { state: "online" };
  const events = new Set<(event: EngineEvent) => void>();
  return {
    server: { id: "local", name: "Example computer", url: "http://127.0.0.1:4680", token: "synthetic-local" },
    workspace: { id: "workspace", state: "active" },
    me: { host_owner: true, role: "owner", device_id: null } as Me,
    status,
    events,
    engine: {
      getStatus: () => status,
      onEvent: (handler: (event: EngineEvent) => void) => {
        events.add(handler);
        return () => void events.delete(handler);
      },
      onReset: () => () => {},
    },
  };
});

vi.mock("@/engine", () => ({
  useEngine: () => context.engine,
  useCurrentServer: () => context.server,
  useOp: () => ({ data: context.me }),
  useStatus: () => context.status,
  useWorkspace: () => context.workspace,
  workspaceHere: () => context.workspace.id,
}));
vi.mock("@/engine/servers", async (original) => ({
  ...(await original<typeof import("@/engine/servers")>()),
  currentServer: () => context.server,
}));

const host = { platform: "desktop", url: context.server.url, token: context.server.token };
const page = { protocol: "tauri:", host: "localhost" };
const sample = {
  id: "login",
  revision: "first",
  origin: "https://example.test",
  updated_at: 1_800_000_000_000,
};
const credentials = { origin: sample.origin, username: "synthetic-user", password: "synthetic-marker" };
const done = { ok: { ok: true } };
const listed = (...entries: (typeof sample)[]) => ({ ok: { locked: false, entries } });
const method = (op: string) => `browser.saved_signins_${op}`;
let nextProfile = 0;

function setup() {
  const native = vi.fn<InvokeSignins>();
  const profile = `profile-${++nextProfile}`;
  const online = { current: true };
  const session = savedSigninsSession(native, "workspace", profile, () => online.current);
  return { native, profile, session, online };
}

afterEach(() => {
  prefs.set({ ...prefs.get(), language: "en" });
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

it("only renders the entry point in an active managed profile on the authenticated local desktop", () => {
  const invoke = vi.fn();
  const nativeWindow = {
    location: page,
    __CHAUSAR__: host,
    __TAURI__: {
      core: { invoke },
      event: { listen: vi.fn() },
      webview: { getCurrentWebview: () => ({ label: "main" }) },
      window: { getCurrentWindow: () => ({ label: "main" }) },
    },
  };
  vi.stubGlobal("window", nativeWindow);
  expect(renderToStaticMarkup(<SavedSignins profile={{ id: "p", kind: "named" }} />)).toContain(
    "Saved sign-ins",
  );
  expect(renderToStaticMarkup(<SavedSignins profile={{ id: "p", kind: "system" }} />)).toBe("");
  vi.stubGlobal("window", { ...nativeWindow, location: { protocol: "https:", host: "host.example.test" } });
  expect(renderToStaticMarkup(<SavedSignins profile={{ id: "p", kind: "named" }} />)).toBe("");
  vi.stubGlobal("window", {
    ...nativeWindow,
    __TAURI__: {
      ...nativeWindow.__TAURI__,
      webview: { getCurrentWebview: () => ({ label: "compact" }) },
      window: { getCurrentWindow: () => ({ label: "compact" }) },
    },
  });
  expect(renderToStaticMarkup(<SavedSignins profile={{ id: "p", kind: "named" }} />)).toBe("");
  expect(invoke).not.toHaveBeenCalled();

  expect(localSigninOwner(page, host, { ...context.server, token: "paired" }, context.me, "named")).toBe(
    false,
  );
  expect(
    localSigninOwner(page, host, { ...context.server, url: "https://remote.test" }, context.me, "named"),
  ).toBe(false);
  expect(localSigninOwner(page, host, context.server, { ...context.me, host_owner: false }, "named")).toBe(
    false,
  );
  expect(localSigninOwner(page, host, context.server, { ...context.me, device_id: "paired" }, "named")).toBe(
    false,
  );
  expect(localSigninOwner(page, host, context.server, undefined, "named")).toBe(false);
  expect(
    localSigninOwner(
      { protocol: "http:", host: "tauri.localhost" },
      host,
      context.server,
      context.me,
      "shared",
    ),
  ).toBe(true);
});

it("uses a native keyboard-submit form with blank credential fields and Hindi labels", () => {
  prefs.set({ ...prefs.get(), language: "hi" });
  const markup = renderToStaticMarkup(<SigninForm target={sample} save={vi.fn()} cancel={vi.fn()} />);
  expect(markup).toContain('<form autoComplete="off"');
  expect(markup).toContain('type="submit"');
  expect(markup).toContain('type="button"');
  expect(markup).toMatch(
    /<label[^>]+for="([^"]+)"[^>]*>पासवर्ड<\/label>.*?<input[^>]+id="\1"[^>]+type="password"/,
  );
  expect(markup).toContain("उपयोगकर्ता नाम");
  expect(markup).toContain("साइन-इन बदलें");
  expect(markup).toContain('value="https://example.test"');
  expect(markup.match(/\bvalue=/g)).toHaveLength(1);
  expect(markup).not.toContain(" name=");
});

it("accepts only a canonicalizable HTTPS origin and never a route or embedded sign-in", () => {
  expect(signinOrigin(" HTTPS://EXAMPLE.test:443/ ")).toBe(sample.origin);
  expect(signinOrigin("https://[::1]:8443")).toBe("https://[::1]:8443");
  for (const value of [
    "http://example.test",
    "https://example.test/path",
    "https://example.test?",
    "https://@example.test",
    "https://example.test:\\",
    "https://example.test:",
    "https://exa\tmple.test",
  ]) {
    expect(signinOrigin(value)).toBeNull();
  }
});

it("sends only the native command, with an exact profile and revision, and projects replies to metadata", async () => {
  const { native, profile, session } = setup();
  native
    .mockResolvedValueOnce(done)
    .mockResolvedValueOnce(listed())
    .mockResolvedValueOnce({ ok: { ...sample, ...credentials } })
    .mockResolvedValueOnce({ ok: { ...sample, revision: "second" } })
    .mockResolvedValue(done);
  try {
    await session.unlock();
    await session.change({ kind: "save", credentials });
    expect(session.getState().entries).toStrictEqual([sample]);
    await session.change({ kind: "save", target: sample, credentials });
    const [target] = session.getState().entries;
    expect(target?.revision).toBe("second");
    await session.change({ kind: "delete", target: target! });
    expect(session.getState().entries).toEqual([]);
    expect(native.mock.calls).toEqual([
      ["saved_signins", { op: method("unlock"), input: { profile }, workspace: "workspace" }],
      ["saved_signins", { op: method("list"), input: { profile }, workspace: "workspace" }],
      ["saved_signins", { op: method("create"), input: { profile, ...credentials }, workspace: "workspace" }],
      [
        "saved_signins",
        {
          op: method("update"),
          input: { profile, id: sample.id, revision: "first", ...credentials },
          workspace: "workspace",
        },
      ],
      [
        "saved_signins",
        {
          op: method("delete"),
          input: { profile, id: sample.id, revision: "second" },
          workspace: "workspace",
        },
      ],
    ]);
  } finally {
    session.lock();
  }
});

it("drops metadata on server expiry or an unavailable command and presents only a safe error code", async () => {
  const { native, session } = setup();
  native
    .mockResolvedValueOnce(done)
    .mockResolvedValueOnce(listed(sample))
    .mockResolvedValueOnce({ ok: { locked: true, entries: [sample] } })
    .mockResolvedValueOnce(done)
    .mockRejectedValueOnce(new Error("unexpected native detail"));
  await session.unlock();
  expect(session.getState().entries).toEqual([sample]);
  await session.check();
  expect(session.getState()).toEqual({ phase: "locked", entries: [], problem: "expired" });
  await session.unlock();
  expect(session.getState()).toEqual({ phase: "locked", entries: [], problem: "unavailable" });
});

it("refreshes a conflict without keeping typed values or restarting the idle timer", async () => {
  vi.useFakeTimers();
  const { native, session } = setup();
  const changed = { ...sample, revision: "different" };
  native
    .mockResolvedValueOnce(done)
    .mockResolvedValueOnce(listed(sample))
    .mockResolvedValueOnce({ error: { code: "conflict", message: credentials.password } })
    .mockResolvedValueOnce(listed(changed))
    .mockResolvedValue(done);
  await session.unlock();
  await vi.advanceTimersByTimeAsync(299_000);
  await session.change({ kind: "save", target: sample, credentials });
  expect(session.getState()).toEqual({ phase: "unlocked", entries: [changed], problem: "conflict" });
  await vi.advanceTimersByTimeAsync(1_000);
  expect(session.getState()).toEqual({ phase: "locked", entries: [], problem: "expired" });
});

it("only extends the idle deadline after a successful mutation", async () => {
  vi.useFakeTimers();
  const { native, session } = setup();
  const updated = { ...sample, revision: "second" };
  native
    .mockResolvedValueOnce(done)
    .mockResolvedValueOnce(listed())
    .mockResolvedValueOnce({ ok: sample })
    .mockResolvedValueOnce(listed({ ...credentials, ...updated }))
    .mockResolvedValue(done);
  await session.unlock();
  await vi.advanceTimersByTimeAsync(240_000);
  await session.change({ kind: "save", credentials });
  await vi.advanceTimersByTimeAsync(240_000);
  await session.check();
  expect(session.getState()).toEqual({ phase: "unlocked", entries: [updated] });
  await vi.advanceTimersByTimeAsync(60_000);
  expect(session.getState().phase).toBe("locked");
  expect(session.getState().entries).toEqual([]);
});

it.each([
  ["old metadata", listed(sample)],
  ["a locked result", { ok: { locked: true, entries: [] } }],
])("ignores a pending check returning %s after a local mutation", async (_, response) => {
  const { native, session } = setup();
  const late = Promise.withResolvers<unknown>();
  const updated = { ...sample, revision: "second" };
  native
    .mockResolvedValueOnce(done)
    .mockResolvedValueOnce(listed(sample))
    .mockReturnValueOnce(late.promise)
    .mockResolvedValueOnce({ ok: updated })
    .mockResolvedValueOnce(listed(updated))
    .mockResolvedValue(done);
  try {
    await session.unlock();
    const check = session.check();
    await session.change({ kind: "save", target: sample, credentials });
    await session.check();
    late.resolve(response);
    await check;
    expect(session.getState()).toEqual({ phase: "unlocked", entries: [updated] });
    expect(native.mock.calls.map(([, args]) => args.op)).toEqual(
      ["unlock", "list", "list", "update", "list"].map(method),
    );
  } finally {
    session.lock();
  }
});

it("rejects a target removed by a refresh and discards later checks after locking", async () => {
  const { native, session } = setup();
  const late = Promise.withResolvers<unknown>();
  native
    .mockResolvedValueOnce(done)
    .mockResolvedValueOnce(listed(sample))
    .mockResolvedValueOnce(listed())
    .mockReturnValueOnce(late.promise)
    .mockResolvedValue(done);
  await session.unlock();
  await session.check();
  await session.change({ kind: "delete", target: sample });
  expect(session.getState()).toEqual({ phase: "unlocked", entries: [], problem: "conflict" });
  const check = session.check();
  session.lock();
  late.resolve(listed(sample));
  await check;
  expect(session.getState()).toEqual({ phase: "locked", entries: [], problem: undefined });
  expect(native.mock.calls.map(([, args]) => args.op)).toEqual(
    ["unlock", "list", "list", "list", "lock"].map(method),
  );
});

it("discards a response after the profile editor closes and locks before reopening that scope", async () => {
  const { native, session, profile } = setup();
  const late = Promise.withResolvers<unknown>();
  const reading = Promise.withResolvers<void>();
  native
    .mockResolvedValueOnce(done)
    .mockImplementationOnce(() => {
      reading.resolve();
      return late.promise;
    })
    .mockResolvedValueOnce(done)
    .mockResolvedValueOnce(done)
    .mockResolvedValueOnce(listed());
  const first = session.unlock();
  await reading.promise;
  session.lock();
  const reopened = savedSigninsSession(native, "workspace", profile, () => true);
  try {
    await reopened.unlock();
    late.resolve(listed(sample));
    await first;
    expect(session.getState().entries).toEqual([]);
    expect(reopened.getState().entries).toEqual([]);
    expect(native.mock.calls.map(([, args]) => args.op)).toEqual(
      ["unlock", "list", "lock", "unlock", "list"].map(method),
    );
  } finally {
    reopened.lock();
  }
});

it("cannot restore mutation metadata after a disconnect or context change", async () => {
  const { native, session, online } = setup();
  const late = Promise.withResolvers<unknown>();
  native
    .mockResolvedValueOnce(done)
    .mockResolvedValueOnce(listed())
    .mockReturnValueOnce(late.promise)
    .mockResolvedValue(done);
  await session.unlock();
  const saving = session.change({ kind: "save", credentials });
  online.current = false;
  session.lock();
  late.resolve({ ok: sample });
  await saving;
  expect(session.getState().entries).toEqual([]);
  await session.unlock();
  expect(native.mock.calls.filter(([, args]) => args.op === method("unlock"))).toHaveLength(1);
});

function mountSignins(native: InvokeSignins, registered = Promise.resolve()) {
  const dom = Object.assign(new Document(), { hasFocus: (): boolean => true });
  const retirements = new Set<() => void>();
  const shell = Object.assign(new EventTarget(), {
    HTMLIFrameElement: class {},
    location: page,
    setInterval,
    clearInterval,
    __CHAUSAR__: host,
    __TAURI__: {
      core: { invoke: native },
      event: {
        async listen(name: string, receive: () => void, { target }: { target: string }) {
          expect(name).toBe("saved-signins-retired");
          expect(target).toBe("main");
          await registered;
          retirements.add(receive);
          return () => void retirements.delete(receive);
        },
      },
      webview: { getCurrentWebview: () => ({ label: "main" }) },
      window: { getCurrentWindow: () => ({ label: "main" }) },
    },
  });
  dom.defaultView = shell;
  vi.stubGlobal("window", shell);
  vi.stubGlobal("document", dom);
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  const root = createRoot(dom.body as never);
  async function show(id: string, section: VaultSection = "signins") {
    const Editor = section === "contacts" ? BrowserContacts : SavedSignins;
    await act(async () =>
      root.render(
        <StrictMode>
          <Editor profile={{ id, kind: "named" }} />
        </StrictMode>,
      ),
    );
  }
  async function click(label: string) {
    const [button] = dom.body.find((node) => node.tagName === "BUTTON" && node.textContent === label);
    expect(button, label).toBeDefined();
    await act(async () => {
      dispatch(dom.body, button!, "click");
    });
  }
  function inputs() {
    return dom.body.find((node) => node.tagName === "INPUT") as (Element & { value: string })[];
  }
  function retire() {
    return act(async () => {
      for (const receive of retirements) receive();
    });
  }
  function event(fields: Partial<EngineEvent>) {
    return act(async () => {
      for (const receive of context.events) {
        receive({
          topic: "browser_profiles",
          kind: "emptied",
          workspace_id: context.workspace.id,
          entity_id: "profile-ui-reset",
          seq: 1,
          at: 0,
          actor: "owner",
          data: {},
          ...fields,
        });
      }
    });
  }
  return { dom, shell, root, show, click, inputs, retire, event };
}

function lockChannels() {
  const open = new Set<Channel>();
  const posted: { sender: Channel; data: unknown }[] = [];
  class Channel {
    onmessage?: (event: { data: unknown }) => void;

    constructor(readonly name: string) {
      open.add(this);
    }

    postMessage(data: unknown) {
      if (!open.has(this)) throw new Error("Channel is closed");
      posted.push({ sender: this, data });
      for (const peer of open) {
        if (peer === this || peer.name !== this.name) continue;
        queueMicrotask(() => {
          if (open.has(peer)) peer.onmessage?.({ data });
        });
      }
    }

    close() {
      open.delete(this);
    }
  }

  Object.assign(window, { BroadcastChannel: Channel });
  return { open, posted };
}

it.each([
  ["signins", "Saved sign-ins", "Unlock saved sign-ins", "Add sign-in"],
  ["contacts", "Contact profiles", "Unlock contact profiles", "Add contact profile"],
] as const)(
  "clears a background %s draft and list only when a peer locks the same scope",
  async (section, disclosure, unlock, add) => {
    const profile = `profile-window-${section}`;
    const workspace = context.workspace.id;
    const late = Promise.withResolvers<unknown>();
    const native = vi
      .fn<InvokeSignins>()
      .mockResolvedValueOnce(done)
      .mockResolvedValueOnce(listed(sample))
      .mockReturnValueOnce(late.promise);
    const { dom, shell, root, show, click, inputs } = mountSignins(native);
    const { open, posted } = lockChannels();
    const peerNative = vi.fn<InvokeSignins>(async (_, { op }) => (op.endsWith("_list") ? listed() : done));
    const peer = savedSigninsSession(peerNative, workspace, profile, () => true, section);
    try {
      await show(profile, section);
      await click(disclosure);
      expect(open.size).toBe(1);
      await click(unlock);
      await click(add);
      const fields = inputs();
      fields[0]!.value = sample.origin;
      fields[1]!.value = "synthetic-draft";
      fields[1]!.focus();
      await act(async () => void shell.dispatchEvent(new Event("focus")));
      dom.hasFocus = () => false;

      for (const [ws, id, part] of [
        ["other-workspace", profile, section],
        [workspace, "other-profile", section],
        [workspace, profile, section === "contacts" ? "signins" : "contacts"],
      ] as const) {
        const unrelated = savedSigninsSession(peerNative, ws, id, () => true, part);
        unrelated.listenForLocks();
        try {
          await unrelated.unlock();
          await act(async () => unrelated.lock());
          expect(inputs()).toEqual(fields);
          expect(fields[1]!.value).toBe("synthetic-draft");
          expect(dom.body.textContent).toContain(sample.origin);
        } finally {
          unrelated.dispose();
        }
      }

      peer.listenForLocks();
      await peer.unlock();
      await act(async () => {
        if (section === "contacts") peer.dispose();
        else peer.lock();
      });
      expect(inputs()).toHaveLength(0);
      expect(fields.map((field) => field.value)).toEqual(fields.map(() => ""));
      expect(dom.body.textContent).not.toContain(sample.origin);
      expect(dom.activeElement.textContent).toBe(unlock);
      expect(posted.map(({ data }) => data)).toEqual(["lock", "lock", "lock", "lock"]);

      await act(async () => late.resolve(listed(sample)));
      expect(dom.body.textContent).not.toContain(sample.origin);
      expect(native.mock.calls.map(([, { op }]) => op.split("_").at(-1))).toEqual(["unlock", "list", "list"]);
    } finally {
      peer.dispose();
      await act(async () => root.unmount());
    }
    expect(open.size).toBe(0);
  },
);

it.each(["unlock", "list"])("invalidates an in-flight %s once on duplicate peer locks", async (waiting) => {
  vi.stubGlobal("window", {});
  const { open, posted } = lockChannels();
  // The two webviews have separate module-level queues for native controls.
  vi.resetModules();
  const { savedSigninsSession: peerSession } = await import("@/features/browser/saved-signins-session");
  const workspace = "workspace";
  const profile = "profile-opening-window";
  const late = Promise.withResolvers<unknown>();
  const started = Promise.withResolvers<void>();
  const locked = Promise.withResolvers<void>();
  const native = vi.fn<InvokeSignins>(async (_, { op }) => {
    if (op === method("lock")) locked.resolve();
    if (op !== method(waiting)) return done;
    started.resolve();
    return late.promise;
  });
  const peerNative = vi.fn<InvokeSignins>(async (_, { op }) => (op === method("list") ? listed() : done));
  const session = savedSigninsSession(native, workspace, profile, () => true);
  const peer = peerSession(peerNative, workspace, profile, () => true);
  const changed = vi.fn();
  session.subscribe(changed);
  try {
    session.listenForLocks();
    session.listenForLocks();
    peer.listenForLocks();
    expect(open.size).toBe(2);
    await peer.unlock();
    const opening = session.unlock();
    await started.promise;

    peer.lock();
    posted[0]!.sender.postMessage("lock");
    await Promise.resolve();
    expect(session.getState()).toMatchObject({ phase: "locked", entries: [] });
    expect(changed).toHaveBeenCalledTimes(2);
    expect(native).toHaveBeenCalledTimes(waiting === "unlock" ? 1 : 2);
    expect(peerNative).toHaveBeenLastCalledWith("saved_signins", {
      op: method("lock"),
      workspace,
      input: { profile },
    });

    late.resolve(waiting === "unlock" ? done : listed(sample));
    await opening;
    if (waiting === "unlock") await locked.promise;
    expect(session.getState()).toMatchObject({ phase: "locked", entries: [] });
    expect(changed).toHaveBeenCalledTimes(2);
    expect(native.mock.calls.map(([, { op }]) => op)).toEqual(
      (waiting === "unlock" ? ["unlock", "lock"] : ["unlock", "list"]).map(method),
    );
    expect(posted).toHaveLength(2);
  } finally {
    peer.dispose();
    session.dispose();
  }
  expect(open.size).toBe(0);
});

it("broadcasts once on pagehide, closes the channel and listens again after pageshow", async () => {
  const native = vi.fn<InvokeSignins>(async (_, { op }) => (op === method("list") ? listed(sample) : done));
  const { dom, shell, root, show, click } = mountSignins(native);
  const { open, posted } = lockChannels();
  try {
    await show("profile-window-pagehide");
    await click("Saved sign-ins");
    await click("Unlock saved sign-ins");
    expect(dom.body.textContent).toContain(sample.origin);

    await act(async () => {
      shell.dispatchEvent(new Event("pagehide"));
      shell.dispatchEvent(new Event("pagehide"));
    });
    expect(dom.body.textContent).not.toContain(sample.origin);
    expect(posted.map(({ data }) => data)).toEqual(["lock"]);
    expect(open.size).toBe(0);

    shell.dispatchEvent(new Event("pageshow"));
    shell.dispatchEvent(new Event("pageshow"));
    expect(open.size).toBe(1);
  } finally {
    await act(async () => root.unmount());
  }
  expect(open.size).toBe(0);
  expect(posted).toHaveLength(1);
});

it("clears live inputs before an Enter submission and when another profile replaces the editor", async () => {
  prefs.set({ ...prefs.get(), language: "hi" });
  const native = vi
    .fn<InvokeSignins>()
    .mockResolvedValueOnce(done)
    .mockResolvedValueOnce(listed())
    .mockResolvedValue(done);
  const { dom, root, show, click, inputs } = mountSignins(native);
  try {
    await show("profile-ui-one");
    await click("सहेजे गए साइन-इन");
    await click("सहेजे गए साइन-इन अनलॉक करें");
    await click("साइन-इन जोड़ें");
    const [origin, username, password] = inputs();
    expect(dom.activeElement).toBe(origin);
    origin!.value = sample.origin;
    username!.value = credentials.username;
    password!.value = credentials.password;
    let clearedAtSubmission = false;
    native.mockImplementationOnce(async () => {
      clearedAtSubmission = [origin!.value, username!.value, password!.value].every((value) => value === "");
      return { ok: sample };
    });
    const [form] = dom.body.find((node) => node.tagName === "FORM");
    const [submitButton] = dom.body.find(
      (node) => node.tagName === "BUTTON" && node.textContent === "साइन-इन सहेजें",
    );
    await act(async () => {
      // The fake DOM leaves the focused submit button's native activation to this fixture.
      submitButton!.focus();
      const key = dispatch(dom.body, submitButton!, "keydown", { key: "Enter" });
      expect(key.defaultPrevented).toBe(false);
      const submit = dispatch(dom.body, form!, "submit");
      expect(submit.defaultPrevented).toBe(true);
    });
    expect(inputs()).toHaveLength(0);
    expect(clearedAtSubmission).toBe(true);
    expect([origin!.value, username!.value, password!.value]).toEqual(["", "", ""]);
    expect(native.mock.calls[2]?.[1]).toMatchObject({
      op: method("create"),
      input: { ...credentials, profile: "profile-ui-one" },
      workspace: "workspace",
    });
    expect(dom.body.textContent).toContain(sample.origin);
    await click("बदलें");
    const [replacementOrigin, replacementUser, replacementPassword] = inputs();
    expect(replacementOrigin?.value).toBe(sample.origin);
    expect([replacementUser?.value, replacementPassword?.value]).toEqual(["", ""]);
    replacementUser!.value = credentials.username;
    replacementPassword!.value = credentials.password;
    await show("profile-ui-two");
    expect([replacementUser?.value, replacementPassword?.value]).toEqual(["", ""]);
    expect(dom.body.textContent).not.toContain(sample.origin);
    expect(native.mock.lastCall?.[1]).toMatchObject({
      op: method("lock"),
      input: { profile: "profile-ui-one" },
    });
    native.mockRejectedValueOnce(new Error("synthetic native failure"));
    await click("सहेजे गए साइन-इन");
    await click("सहेजे गए साइन-इन अनलॉक करें");
    expect(dom.body.textContent).toContain("इस डेस्कटॉप पर सहेजे गए साइन-इन उपलब्ध नहीं हैं");
    expect(inputs()).toHaveLength(0);
  } finally {
    await act(async () => root.unmount());
  }
});

it("refreshes on focus and periodically, clearing only an editor whose target changed", async () => {
  vi.useFakeTimers();
  const other = { ...sample, id: "other", origin: "https://other.example.test" };
  const updated = { ...sample, revision: "second" };
  const native = vi
    .fn<InvokeSignins>()
    .mockResolvedValueOnce(done)
    .mockResolvedValueOnce(listed(sample))
    .mockResolvedValueOnce(listed(sample, other))
    .mockResolvedValueOnce(listed(updated, other))
    .mockResolvedValueOnce(listed(other))
    .mockResolvedValue(done);
  const { dom, shell, root, show, click, inputs } = mountSignins(native);
  const focus = () => act(async () => void shell.dispatchEvent(new Event("focus")));
  try {
    await show("profile-ui-refresh");
    await click("Saved sign-ins");
    await click("Unlock saved sign-ins");
    await click("Replace");
    const [origin, username, password] = inputs();
    const fields = [origin!, username!, password!];
    username!.value = credentials.username;
    password!.value = credentials.password;
    password!.focus();

    await focus();
    expect(dom.body.textContent).toContain(other.origin);
    expect(inputs()).toEqual(fields);
    expect(fields.map((field) => field.value)).toEqual([
      sample.origin,
      credentials.username,
      credentials.password,
    ]);
    expect(dom.activeElement).toBe(password);

    await act(async () => vi.advanceTimersByTimeAsync(15_000));
    expect(inputs()).toHaveLength(0);
    expect(fields.map((field) => field.value)).toEqual(["", "", ""]);
    expect(dom.activeElement.textContent).toBe("Add sign-in");
    expect(dom.body.textContent).toContain("That saved sign-in changed or was deleted.");

    await click("Delete");
    expect(dom.body.textContent).toContain(`Delete the saved sign-in for ${sample.origin}?`);
    await focus();
    expect(dom.body.textContent).not.toContain(sample.origin);
    expect(dom.body.textContent).not.toContain("Delete saved sign-in");
    expect(native.mock.calls.map(([, args]) => args.op)).toEqual(
      ["unlock", "list", "list", "list", "list"].map(method),
    );
  } finally {
    await act(async () => root.unmount());
  }
});

it("keeps unlock disabled until the native retirement listener is registered", async () => {
  const ready = Promise.withResolvers<void>();
  const native = vi.fn<InvokeSignins>().mockResolvedValueOnce(done).mockResolvedValueOnce(listed());
  const { dom, root, show, click } = mountSignins(native, ready.promise);
  try {
    await show("profile-listener");
    await click("Saved sign-ins");
    const [unlock] = dom.body.find(
      (node) => node.textContent === "Unlock saved sign-ins" && node.tagName === "BUTTON",
    );
    expect(unlock?.getAttribute("disabled")).not.toBeNull();
    expect(native).not.toHaveBeenCalled();
    await act(async () => ready.resolve());
    await click("Unlock saved sign-ins");
    expect(dom.body.textContent).toContain("No saved sign-ins in this profile.");
  } finally {
    await act(async () => root.unmount());
  }
});

it.each(["native", "emptied", "forgotten", "account"])(
  "clears the list and typed replacement on a %s notification while unfocused and ignores the old list reply",
  async (signal) => {
    const late = Promise.withResolvers<unknown>();
    const native = vi
      .fn<InvokeSignins>()
      .mockResolvedValueOnce(done)
      .mockResolvedValueOnce(listed(sample))
      .mockReturnValueOnce(late.promise)
      .mockResolvedValue(done);
    const { dom, shell, root, show, click, inputs, retire, event } = mountSignins(native);
    try {
      await show("profile-ui-reset");
      await click("Saved sign-ins");
      await click("Unlock saved sign-ins");
      await click("Replace");
      const [origin, username, password] = inputs();
      username!.value = credentials.username;
      password!.value = credentials.password;
      password!.focus();
      await act(async () => void shell.dispatchEvent(new Event("focus")));
      dom.hasFocus = () => false;

      await event({ workspace_id: "another-workspace" });
      await event({ entity_id: "another-profile" });
      await event({ kind: "updated" });
      await event({ topic: "account_sessions", kind: "updated", workspace_id: null, entity_id: "account" });
      expect(password!.value).toBe(credentials.password);

      if (signal === "native") await retire();
      else if (signal === "account")
        await event({ topic: "account", kind: "updated", workspace_id: null, entity_id: "account" });
      else await event({ kind: signal });

      expect(dom.body.textContent).not.toContain(sample.origin);
      expect(inputs()).toHaveLength(0);
      expect([origin!.value, username!.value, password!.value]).toEqual(["", "", ""]);
      expect(dom.activeElement.textContent).toBe("Unlock saved sign-ins");
      expect(context.engine.getStatus().state).toBe("online");
      await act(async () => late.resolve(listed(sample)));
      expect(dom.body.textContent).not.toContain(sample.origin);
      expect(native.mock.calls.map(([, args]) => args.op)).toEqual(
        (signal === "native" ? ["unlock", "list", "list"] : ["unlock", "list", "list", "lock"]).map(method),
      );
    } finally {
      await act(async () => root.unmount());
    }
  },
);

it.each(["native", "emptied", "account"])(
  "ignores an unlock list already in flight at %s",
  async (signal) => {
    const late = Promise.withResolvers<unknown>();
    const native = vi
      .fn<InvokeSignins>()
      .mockResolvedValueOnce(done)
      .mockReturnValueOnce(late.promise)
      .mockResolvedValue(done);
    const { dom, root, show, click, retire, event } = mountSignins(native);
    try {
      await show("profile-ui-reset");
      await click("Saved sign-ins");
      await click("Unlock saved sign-ins");
      expect(native.mock.calls.map(([, args]) => args.op)).toEqual(["unlock", "list"].map(method));
      if (signal === "native") await retire();
      else if (signal === "account") await event({ topic: "account", kind: "updated", workspace_id: null });
      else await event({});
      await act(async () => late.resolve(listed(sample)));
      expect(dom.body.textContent).toContain("Unlock saved sign-ins");
      expect(dom.body.textContent).not.toContain(sample.origin);
      expect(native.mock.calls.map(([, args]) => args.op)).toEqual(["unlock", "list", "lock"].map(method));
    } finally {
      await act(async () => root.unmount());
    }
  },
);

it.each([
  ["changed", [{ ...sample, revision: "second" }], "native"],
  ["unchanged", [sample], "lost reply"],
  ["missing", [], "lost reply"],
  [undefined, [], "profile reset"],
  [undefined, [], "account change"],
] as const)(
  "reconciles an interrupted replacement as %s without keeping the origin or credentials",
  async (expected, entries, signal) => {
    const { native, session } = setup();
    const late = Promise.withResolvers<unknown>();
    native
      .mockResolvedValueOnce(done)
      .mockResolvedValueOnce(listed(sample))
      .mockReturnValueOnce(late.promise)
      .mockImplementation(async (_, args) => (args.op === method("list") ? listed(...entries) : done));
    try {
      await session.unlock();
      const saving = session.change({ kind: "save", target: sample, credentials });
      if (signal === "native") session.retired();
      if (signal === "profile reset") session.profileReset();
      if (signal === "account change") session.identityChanged();
      if (signal === "lost reply") late.reject(new Error("Synthetic response lost"));
      else late.resolve({ ok: { ...sample, revision: "late" } });
      await saving;
      const locked = session.getState();
      expect(locked.phase).toBe("locked");
      expect(locked.entries).toEqual([]);
      expect(locked.recovery).toBe(expected ? "unlock" : undefined);
      expect(JSON.stringify(locked)).not.toMatch(/example\.test|synthetic|first|late|second/);
      await session.unlock();
      expect(session.getState().entries).toEqual(entries);
      expect(session.getState().recovery).toBe(expected);
      expect(native.mock.calls.filter(([, args]) => args.op === method("update"))).toHaveLength(1);
    } finally {
      session.lock();
    }
  },
);

it("explains a same-time replacement after reopening and keeps the internal references off screen", async () => {
  const updated = { ...sample, revision: "synthetic-replacement-revision" };
  const native = vi
    .fn<InvokeSignins>()
    .mockResolvedValueOnce(done)
    .mockResolvedValueOnce(listed(sample))
    .mockRejectedValueOnce(new Error("Synthetic response lost"))
    .mockResolvedValueOnce(done)
    .mockResolvedValueOnce(done)
    .mockResolvedValueOnce(listed(updated))
    .mockResolvedValue(done);
  const { dom, root, show, click, inputs } = mountSignins(native);
  try {
    await show("profile-replacement");
    await click("Saved sign-ins");
    await click("Unlock saved sign-ins");
    await click("Replace");
    const [, username, password] = inputs();
    username!.value = credentials.username;
    password!.value = credentials.password;
    const [form] = dom.body.find((node) => node.tagName === "FORM");
    await act(async () => void dispatch(dom.body, form!, "submit"));
    expect(dom.body.textContent).toContain("Unlock and check the list before trying again.");
    expect(dom.body.textContent).not.toContain(sample.origin);
    expect([username!.value, password!.value]).toEqual(["", ""]);
    await click("Unlock saved sign-ins");
    expect(dom.body.textContent).toContain(sample.origin);
    expect(dom.body.textContent).toContain("Another edit could have changed it.");
    expect(dom.body.textContent).toContain("replace it with the details you want.");
    expect(dom.body.textContent).not.toContain(updated.revision);
    expect(dom.body.textContent).not.toContain(credentials.username);
    expect(dom.body.textContent).not.toContain(credentials.password);
  } finally {
    await act(async () => root.unmount());
  }
});

const totals = { imported: 1, existing: 2, duplicate: 3, invalid: 4, full: 5 };

it("asks the shell to choose a file for this profile and reloads only masked entries", async () => {
  const { native, profile, session } = setup();
  native
    .mockResolvedValueOnce(done)
    .mockResolvedValueOnce(listed())
    .mockResolvedValueOnce({ ok: totals })
    .mockResolvedValueOnce(listed(sample))
    .mockResolvedValue(done);
  await session.unlock();
  await session.importFile();
  expect(native.mock.calls[2]).toEqual([
    "saved_signins",
    { op: method("import"), workspace: "workspace", input: { profile } },
  ]);
  expect(native.mock.calls.map(([, args]) => args.op)).toEqual(
    ["unlock", "list", "import", "list"].map(method),
  );
  expect(session.getState()).toEqual({ phase: "unlocked", entries: [sample], imported: totals });
  session.dispose();
});

it("keeps the current list on cancellation and distinguishes a rejected file", async () => {
  const { native, session } = setup();
  native
    .mockResolvedValueOnce(done)
    .mockResolvedValueOnce(listed(sample))
    .mockResolvedValueOnce({ ok: { cancelled: true } })
    .mockResolvedValueOnce({ error: { code: "invalid_input" } })
    .mockResolvedValue(done);
  await session.unlock();
  await session.importFile();
  expect(session.getState()).toEqual({ phase: "unlocked", entries: [sample] });
  await session.importFile();
  expect(session.getState()).toEqual({ phase: "unlocked", entries: [sample], imported: "invalid" });
  expect(native).toHaveBeenCalledTimes(4);
  session.dispose();
});

it("keeps an interrupted import uncertain if a response is malformed or the refresh fails", async () => {
  for (const reply of [
    { ...totals, filename: "fixture.csv" },
    { ...totals, imported: 201 },
    { ...totals, invalid: 2000 },
    totals,
  ]) {
    const { native, session } = setup();
    native
      .mockResolvedValueOnce(done)
      .mockResolvedValueOnce(listed())
      .mockResolvedValueOnce({ ok: reply })
      .mockResolvedValueOnce({ error: { code: "invalid_input" } })
      .mockResolvedValue(done);
    await session.unlock();
    await session.importFile();
    expect(session.getState()).toMatchObject({ phase: "locked", entries: [], recovery: "unlock" });
    expect(session.getState().imported).toBeUndefined();
    expect(JSON.stringify(session.getState())).not.toContain("fixture.csv");
    session.dispose();
  }
});

it("drops an old file result after locking and unlocking even when a picker is still open", async () => {
  const { native, session } = setup();
  const late = Promise.withResolvers<unknown>();
  native
    .mockResolvedValueOnce(done)
    .mockResolvedValueOnce(listed(sample))
    .mockReturnValueOnce(late.promise)
    .mockResolvedValueOnce(done)
    .mockResolvedValueOnce(done)
    .mockResolvedValueOnce(listed())
    .mockResolvedValue(done);
  await session.unlock();
  const selecting = session.importFile();
  await session.importFile();
  session.lock();
  await session.unlock();
  late.resolve({ ok: totals });
  await selecting;
  expect(session.getState()).toEqual({ phase: "unlocked", entries: [], recovery: "check" });
  expect(native.mock.calls.map(([, args]) => args.op)).toEqual(
    ["unlock", "list", "import", "lock", "unlock", "list"].map(method),
  );
  session.dispose();
});

it("names the destination and explains skipped sites in English and Hindi", () => {
  for (const language of ["en", "hi"] as const) {
    prefs.set({ ...prefs.get(), language });
    const markup = renderToStaticMarkup(
      <SigninImport
        workspace="Studio"
        profile="Research"
        disabled={false}
        choose={async () => {}}
        result={totals}
      />,
    );
    expect(markup).toContain("Studio");
    expect(markup).toContain("Research");
    expect(markup).toContain('role="status"');
    expect(markup).toContain(language === "en" ? "Choose CSV and import" : "CSV चुनकर साइन-इन जोड़ें");
    expect(markup).toContain(
      language === "en" ? "Rows with repeated sites · 3" : "दोहराई गई साइटों की पंक्तियाँ · 3",
    );
  }
});
