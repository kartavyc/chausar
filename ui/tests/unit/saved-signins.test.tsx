import { act, StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, expect, it, vi } from "vitest";
import type { Me } from "@/contracts";
import { SavedSignins, SigninForm } from "@/features/browser/saved-signins";
import {
  localSigninOwner,
  savedSigninsSession,
  signinOrigin,
  type InvokeSignins,
} from "@/features/browser/saved-signins-session";
import { prefs } from "@/kit/prefs";
import { dispatch, Document, type Element } from "./fake-dom";

const context = vi.hoisted(() => {
  const status = { state: "online" };
  return {
    server: { id: "local", name: "Example computer", url: "http://127.0.0.1:4680", token: "synthetic-local" },
    workspace: { id: "workspace", state: "active" },
    me: { host_owner: true, role: "owner", device_id: null } as Me,
    status,
    engine: { getStatus: () => status },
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

function mountSignins(native: InvokeSignins) {
  const dom = Object.assign(new Document(), { hasFocus: () => true });
  const shell = Object.assign(new EventTarget(), {
    HTMLIFrameElement: class {},
    location: page,
    setInterval,
    clearInterval,
    __CHAUSAR__: host,
    __TAURI__: {
      core: { invoke: native },
      webview: { getCurrentWebview: () => ({ label: "main" }) },
      window: { getCurrentWindow: () => ({ label: "main" }) },
    },
  });
  dom.defaultView = shell;
  vi.stubGlobal("window", shell);
  vi.stubGlobal("document", dom);
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  const root = createRoot(dom.body as never);
  async function show(id: string) {
    await act(async () =>
      root.render(
        <StrictMode>
          <SavedSignins profile={{ id, kind: "named" }} />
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
  return { dom, shell, root, show, click, inputs };
}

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
