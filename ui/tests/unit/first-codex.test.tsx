import { notifyManager, useQueryClient } from "@tanstack/react-query";
import { act, type ReactNode, useEffect } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { CodexAction, CodexProgram, Provider, Workspace } from "@/contracts";
import { Engine, EngineError, EngineProvider, WorkspaceScope, useOp } from "@/engine";
import { Choices } from "@/features/start/choices";
import { TipProvider } from "@/kit";
import { prefs } from "@/kit/prefs";
import { dispatch, Document, type Element } from "./fake-dom";

const confirm = vi.hoisted(() => vi.fn());
vi.mock("@/kit", async (original) => ({
  ...(await original<typeof import("@/kit")>()),
  Avatar: () => null,
  IconButton: () => null,
  Dialog: ({ title, about, actions }: { title: string; about: string; actions: ReactNode }) => (
    <div role="dialog" aria-label={title}>
      {about}
      {actions}
    </div>
  ),
  confirm,
  toast: vi.fn(),
}));

const server = { id: "local", name: "Fixture engine", url: "http://127.0.0.1:1", token: "fixture" };
const workspace = { id: "workspace-fixture", name: "Sample business" } as Workspace;
const release = { version: "0.182.0", sha256: "ab".repeat(32), bytes: 200000000 };
const missing: Provider = {
  id: "codex",
  name: "Codex",
  kind: "program",
  state: "not_installed",
  fix: { kind: "install", label: "Install Codex" },
  connected: false,
  default: false,
  custom: false,
  models: [],
  limits: [],
  hosts: [],
};
const another: Provider = { ...missing, id: "sample", name: "Sample program", state: "off", fix: null };
const warning = "The fixture program has full access to files.";
const download = {
  id: "attempt-fixture",
  version: release.version,
  received: 50000000,
  total: release.bytes,
};
const initial = {
  revision: "before",
  system_found: false,
  copies: [],
  release_check: { hourly: false, outcome: "never", last_checked_at: null, next_check_at: null },
} satisfies CodexProgram;
const offer: CodexProgram = {
  ...initial,
  available: release,
  release_check: { ...initial.release_check, outcome: "succeeded", last_checked_at: 1 },
};
const initialPrefs = prefs.get();
const onReady = vi.fn();
const action = vi.fn<(input: CodexAction) => Promise<CodexProgram>>();
const recheck = vi.fn();
let desktop: boolean;
let others: Provider[];
let state: CodexProgram | null;
const baseline = { version: "2.4.5", digest: "42".repeat(32), bytes: 117366346 };
let openState: object | null;
const manageOpen = vi.fn();
let codex: Provider;
let paired: boolean;
let root: Root;
let host: Element;
let reread: () => Promise<void>;

const rpc = vi.fn(async (name: string, input: unknown): Promise<unknown> => {
  switch (name) {
    case "system.operations":
      return [
        "people.me",
        "providers.list",
        "providers.detect",
        "providers.recheck",
        "providers.test",
        "providers.set_default",
        "providers.opencode_status",
        "providers.opencode_program",
        "providers.codex_status",
        "providers.codex_program",
      ].map((name) => ({ name }));
    case "people.me":
      return { role: "owner", host_owner: !paired, device_id: paired ? "paired-fixture" : null };
    case "providers.list":
      return [...others, codex];
    case "providers.recheck":
      return recheck(input);
    case "providers.opencode_status":
      return openState;
    case "providers.opencode_program":
      return manageOpen(input);
    case "providers.codex_status":
      return state;
    case "providers.codex_program":
      return action(input as CodexAction);
    default:
      throw new Error(`Unexpected operation ${name}`);
  }
});

beforeEach(() => {
  state = initial;
  openState = null;
  manageOpen.mockReset();
  others = [another];
  desktop = false;
  recheck.mockReset();
  codex = missing;
  paired = false;
  rpc.mockClear();
  action.mockReset().mockRejectedValue(new Error("Unexpected Codex action"));
  confirm.mockReset();
  onReady.mockClear();
  notifyManager.setScheduler((callback) => callback());
  prefs.set({ ...initialPrefs, language: "en" });
  vi.spyOn(Engine.prototype, "open").mockImplementation(function (this: Engine) {
    this.status = { state: "online", version: "fixture" };
  });
  vi.spyOn(Engine.prototype, "close").mockImplementation(() => {});
  vi.spyOn(Engine.prototype, "call").mockImplementation(rpc as Engine["call"]);
  const doc = new Document();
  doc.defaultView = Object.assign(new EventTarget(), {
    document: doc,
    HTMLIFrameElement: class {},
    setTimeout,
    clearTimeout,
  });
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  vi.stubGlobal("document", doc);
  vi.stubGlobal("window", doc.defaultView);
  host = doc.createElement("div");
  doc.body.appendChild(host);
  root = createRoot(host as unknown as HTMLElement);
});

afterEach(async () => {
  await act(() => root.unmount());
  notifyManager.setScheduler((callback) => setTimeout(callback, 0));
  prefs.set(initialPrefs);
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

function Setup() {
  const cache = useQueryClient();
  const list = useOp("providers.list", {});
  useEffect(() => {
    reread = () => cache.invalidateQueries({ queryKey: ["providers.codex_status"] });
  }, [cache]);
  if (desktop && !list.data) return null;
  return (
    <TipProvider>
      <Choices
        firstSetup
        checkOnOpen={false}
        onReady={onReady}
        welcome={
          desktop
            ? {
                optionsKey: "fixture",
                resume: false,
                review: false,
                accounts: null,
                local: null,
              }
            : undefined
        }
      />
    </TipProvider>
  );
}

const render = () =>
  act(() =>
    root.render(
      <EngineProvider server={server}>
        <WorkspaceScope workspace={workspace}>
          <Setup />
        </WorkspaceScope>
      </EngineProvider>,
    ),
  );

const until = (assertion: () => void) =>
  vi.waitFor(
    async () => {
      await act(() => new Promise((resolve) => setTimeout(resolve, 0)));
      assertion();
    },
    { interval: 5 },
  );
const button = (label: string) =>
  host.find(
    (el) => el.tagName === "BUTTON" && (el.textContent === label || el.getAttribute("aria-label") === label),
  )[0];
const row = (name: string) => host.find((el) => el.tagName === "LI" && el.textContent.startsWith(name))[0];
const bars = (within: Element) => within.find((el) => el.getAttribute("role") === "progressbar");
const click = (label: string) =>
  act(() => {
    const target = button(label);
    expect(target, label).toBeDefined();
    dispatch(host, target!, "click", { button: 0 });
  });

const text = {
  en: {
    get: "Get Codex",
    check: "Check for updates",
    checking: "Checking the official release…",
    download: "Download 0.182.0",
    review: "Download Codex 0.182.0?",
    preparing: "Preparing the Codex copy…",
    verifying: "Verifying Codex…",
    use: "Use 0.182.0",
    selecting: "Checking the selected Codex copy…",
    connect: "Use itCodex",
    access: "Before you connect Codex",
  },
  hi: {
    get: "Codex डाउनलोड करें",
    check: "अपडेट खोजें",
    checking: "आधिकारिक संस्करण की जाँच हो रही है…",
    download: "0.182.0 डाउनलोड करें",
    review: "Codex 0.182.0 डाउनलोड करें?",
    preparing: "Codex की प्रति तैयार हो रही है…",
    verifying: "Codex की जाँच हो रही है…",
    use: "0.182.0 इस्तेमाल करें",
    selecting: "Codex की चुनी गई प्रति की जाँच हो रही है…",
    connect: "इसे इस्तेमाल करेंCodex",
    access: "Codex जोड़ने से पहले",
  },
};

it.each(["en", "hi"] as const)(
  "checks, downloads and selects a private copy during setup in %s",
  async (language) => {
    prefs.set({ ...initialPrefs, language });
    const words = text[language];
    const check = Promise.withResolvers<CodexProgram>();
    const transfer = Promise.withResolvers<CodexProgram>();
    const select = Promise.withResolvers<CodexProgram>();
    action
      .mockReturnValueOnce(check.promise)
      .mockReturnValueOnce(transfer.promise)
      .mockReturnValueOnce(select.promise);
    confirm.mockResolvedValueOnce(false).mockResolvedValueOnce(true);
    await render();
    await until(() => expect(button(words.get)).toBeDefined());
    const codexRow = row("Codex")!;
    expect(row("Sample program")).toBeDefined();
    expect(action).not.toHaveBeenCalled();
    await click(words.get);
    expect(action).not.toHaveBeenCalled();
    await click(words.check);
    await until(() => expect(codexRow.textContent).toContain(words.checking));
    state = offer;
    await act(() => check.resolve(offer));
    await until(() => expect(button(words.download)).toBeDefined());
    await click(words.download);
    expect(confirm).toHaveBeenCalledWith(expect.objectContaining({ title: words.review }));
    expect(action.mock.calls).toEqual([[{ action: "check" }]]);
    await click(words.download);
    expect(action).toHaveBeenLastCalledWith({
      action: "download",
      version: release.version,
      sha256: release.sha256,
    });
    await until(() => expect(codexRow.textContent).toContain(words.preparing));
    expect(bars(codexRow)).toHaveLength(0);

    state = { ...offer, download };
    await act(reread);
    await until(() => expect(bars(codexRow)[0]?.getAttribute("aria-valuenow")).toBe("25"));
    expect(bars(row("Sample program")!)).toHaveLength(0);
    state = { ...offer, download: { ...download, received: download.total } };
    await act(reread);
    await until(() => expect(codexRow.textContent).toContain(words.verifying));
    expect(bars(codexRow)).toHaveLength(0);
    expect(button(words.use)).toBeUndefined();

    const saved = { ...offer, revision: "saved", copies: [release] };
    state = saved;
    await act(() => transfer.resolve(saved));
    await until(() => expect(button(words.use)).toBeDefined());
    expect(button(words.connect)).toBeUndefined();
    expect(action).toHaveBeenCalledTimes(2);
    await click(words.use);
    expect(action).toHaveBeenLastCalledWith({ action: "use", revision: "saved", sha256: release.sha256 });
    await until(() => expect(codexRow.textContent).toContain(words.selecting));
    // The managed use operation re-probes the selected executable before returning.
    codex = { ...missing, state: "off", fix: null, before_connect: warning, version: release.version };
    state = { ...saved, revision: "selected", selected: release.sha256 };
    await act(() => select.resolve(state!));
    await until(() => expect(button(words.connect)).toBeDefined());
    expect(row("Codex")).toBe(codexRow);
    await click(words.connect);
    expect(host.find((el) => el.getAttribute("aria-label") === words.access)[0]?.textContent).toContain(
      warning,
    );
    expect(rpc.mock.calls.map(([name]) => name)).not.toContain("providers.connect");
    expect(rpc.mock.calls.map(([name]) => name)).not.toContain("providers.sign_in");
    expect(onReady).not.toHaveBeenCalled();
  },
);

it("cancels the live attempt from the row and requires fresh consent after a failure", async () => {
  state = { ...offer, download };
  action.mockImplementationOnce(async () => {
    return (state = { ...offer, download_recovery: { release, outcome: "cancelled" } });
  });
  action.mockImplementationOnce(async () => {
    state = { ...offer, download_recovery: { release, outcome: "failed" } };
    throw new EngineError({ code: "unavailable", message: "Fixture transfer failed." });
  });
  confirm.mockResolvedValueOnce(true).mockResolvedValueOnce(false);
  await render();
  await until(() => expect(button("Cancel download")).toBeDefined());
  expect(button("Get Codex")?.getAttribute("aria-expanded")).toBe("false");
  await click("Cancel download");
  expect(action).toHaveBeenCalledExactlyOnceWith({ action: "cancel", id: download.id });
  await until(() => expect(row("Codex")?.textContent).toContain("was cancelled"));
  expect(bars(row("Codex")!)).toHaveLength(0);

  await click("Get Codex");
  await click("Retry download");
  await until(() => expect(row("Codex")?.textContent).toContain("Fixture transfer failed."));
  expect(row("Codex")?.textContent).toContain("could not be completed");
  await click("Retry download");
  expect(confirm).toHaveBeenCalledTimes(2);
  expect(action.mock.calls).toEqual([
    [{ action: "cancel", id: download.id }],
    [{ action: "download", version: release.version, sha256: release.sha256 }],
  ]);
});

it.each(["paired owner", "unsupported host"])("keeps manual setup available for %s", async (kind) => {
  paired = kind === "paired owner";
  if (!paired) state = null;
  await render();
  await until(() => expect(row("Sample program")).toBeDefined());
  expect(button("Get Codex")).toBeUndefined();
  await click("Show 1 more to install");
  expect(button("Set upCodex")).toBeDefined();
  expect(rpc.mock.calls.filter(([name]) => name === "providers.codex_status")).toHaveLength(paired ? 0 : 1);
  expect(action).not.toHaveBeenCalled();
});

it("checks a missing app without launching it and recovers from an inconclusive scan", async () => {
  desktop = true;
  state = null;
  const pending = Promise.withResolvers<unknown>();
  recheck
    .mockReturnValueOnce(pending.promise)
    .mockRejectedValueOnce(new EngineError({ code: "unavailable", message: "Check interrupted." }))
    .mockResolvedValueOnce([{ id: "codex", status: "missing" }])
    .mockResolvedValueOnce([{ id: "codex", status: "present" }]);
  await render();
  const plan = "ChatGPT with Codex";
  const check = "Check for Codex again";
  await until(() => expect(button(plan)?.textContent).toContain("Install Codex first"));
  await click(plan);
  expect(recheck).not.toHaveBeenCalled();
  await act(() => {
    button(check)!.focus();
    dispatch(host, button(check)!, "focusin");
  });
  await click(check);
  await until(() => expect(host.textContent).toContain("Looking for Codex"));
  await click(check);
  expect(recheck).toHaveBeenCalledExactlyOnceWith({ id: "codex" });
  await act(() => pending.resolve([{ id: "codex", status: "unchecked" }]));
  await until(() => expect(host.textContent).toContain("Couldn’t confirm the installation"));
  await click(check);
  await until(() => expect(host.textContent).toContain("Check interrupted."));
  await click(check);
  await until(() => expect(host.textContent).toContain("Finish installing Codex"));
  expect(host.textContent).not.toContain("Check interrupted.");
  codex = { ...missing, state: "off", fix: null };
  await click(check);
  await until(() => expect(host.textContent).toContain("Codex was found. Connect it to continue."));
  expect(host.ownerDocument.activeElement.textContent).toContain("Codex was found");
  expect(button("Use itCodex")).toBeDefined();
  expect(recheck.mock.calls).toEqual(Array(4).fill([{ id: "codex" }]));
  expect(action).not.toHaveBeenCalled();
  expect(onReady).not.toHaveBeenCalled();
  expect(rpc.mock.calls.map(([name]) => name)).not.toContain("providers.connect");
});

it("leads with a reviewed OpenCode check when plans are available and distinguishes a saved download", async () => {
  desktop = true;
  state = { ...initial, copies: [release] };
  others = [
    {
      ...another,
      id: "claude",
      name: "Claude Code",
      state: "needs_sign_in",
      fix: { kind: "sign_in", label: "Sign in" },
    },
    { ...another, id: "opencode", name: "OpenCode", before_connect: warning },
    { ...another, id: "openai", name: "OpenAI", kind: "api" },
  ];
  await render();
  await until(() => expect(button("ChatGPT with Codex")?.textContent).toContain("Choose a downloaded copy"));
  const labels = host.find((el) => el.tagName === "BUTTON" && !!el.getAttribute("aria-describedby"));
  expect(labels.map((el) => el.getAttribute("aria-label"))).toEqual([
    "No AI plan",
    "Claude with Claude Code",
    "ChatGPT with Codex",
  ]);
  expect(labels[0]?.textContent).toContain("Check OpenCode for models that don’t need a key.");
  expect(labels[0]?.getAttribute("class")).toContain("bg-accent ");
  expect(labels[1]?.textContent).toContain("App found. Sign in to continue.");
  await click("No AI plan");
  expect(host.ownerDocument.activeElement.textContent).toBe("Without an AI plan");
  expect(button("Check OpenCode models")).toBeDefined();
  expect(host.textContent.indexOf("Check OpenCode models")).toBeLessThan(
    host.textContent.indexOf("Add keyOpenAI"),
  );
  await click("Other AI options");
  await click("Back");
  expect(host.ownerDocument.activeElement.textContent).toBe("Do you have an AI plan?");
  expect(button("Other AI options")?.getAttribute("aria-expanded")).toBe("false");
  expect(recheck).not.toHaveBeenCalled();
  expect(action).not.toHaveBeenCalled();
  expect(rpc.mock.calls.map(([name]) => name)).not.toContain("providers.connect");
});

it("lets a returning owner leave interrupted download recovery without retrying it", async () => {
  desktop = true;
  state = { ...offer, download_recovery: { release, outcome: "interrupted" } };
  await render();
  await until(() => expect(row("Codex")?.textContent).toContain("was interrupted"));
  await click("Show fewer options");
  expect(button("ChatGPT with Codex")).toBeDefined();
  await click("ChatGPT with Codex");
  expect(row("Codex")?.textContent).toContain("was interrupted");
  expect(action).not.toHaveBeenCalled();
});

it.each(["en", "hi"] as const)(
  "guides OpenCode installation and recovers without connecting in %s",
  async (language) => {
    desktop = true;
    prefs.set({ ...initialPrefs, language });
    const hi = language === "hi";
    const plan = hi ? "मेरे पास AI प्लान नहीं है" : "No AI plan";
    const check = hi ? "OpenCode को फिर खोजें" : "Check for OpenCode again";
    const app: Provider = {
      ...missing,
      id: "opencode",
      name: "OpenCode",
      before_connect: warning,
      fix: { kind: "install", label: "Install OpenCode", url: "https://example.invalid/instructions" },
    };
    others = [app];
    const step = () =>
      host.find((el) => el.getAttribute("aria-current") === "step").map((el) => el.textContent);
    const stored = new Map<string, string>();
    vi.stubGlobal("sessionStorage", {
      getItem: (key: string) => stored.get(key) ?? null,
      setItem: (key: string, value: string) => stored.set(key, value),
      removeItem: (key: string) => stored.delete(key),
    });
    recheck
      .mockResolvedValueOnce([{ id: "opencode", status: "missing" }])
      .mockResolvedValueOnce([{ id: "opencode", status: "present" }]);
    await render();
    await until(() => expect(button(plan)?.textContent).toContain("OpenCode"));
    await click(plan);
    expect(step()).toEqual([hi ? "1इंस्टॉल करें" : "1Install"]);
    expect(host.textContent).toContain(hi ? "निर्देश ‘सेट अप’ में देखें" : "Open Set up for instructions.");
    expect([...stored.values()]).toEqual(["opencode"]);
    expect(recheck).not.toHaveBeenCalled();
    await click(check);
    await until(() =>
      expect(host.textContent).toContain(hi ? "इंस्टॉलेशन पूरा करें" : "Finish installing OpenCode"),
    );
    expect(step()).toEqual([hi ? "1इंस्टॉल करें" : "1Install"]);
    others = [{ ...app, state: "off", fix: null }];
    await click(check);
    await until(() => expect(step()).toEqual([hi ? "2मॉडल" : "2Models"]));
    expect(button(hi ? "OpenCode के मॉडल जाँचें" : "Check OpenCode models")).toBeDefined();
    expect(recheck.mock.calls).toEqual([[{ id: "opencode" }], [{ id: "opencode" }]]);
    await click(hi ? "पीछे" : "Back");
    expect(stored.size).toBe(0);
    expect(action).not.toHaveBeenCalled();
    expect(
      rpc.mock.calls
        .map(([op]) => op)
        .filter(
          (op) =>
            ![
              "system.operations",
              "people.me",
              "providers.list",
              "providers.recheck",
              "providers.codex_status",
              "providers.opencode_status",
            ].includes(op),
        ),
    ).toEqual([]);
  },
);

it("keeps a changed connection from reopening a saved OpenCode route", async () => {
  desktop = true;
  vi.stubGlobal("sessionStorage", { getItem: (key: string) => (key.endsWith(".plan") ? "opencode" : null) });
  others = [{ ...another, id: "opencode", name: "OpenCode", before_connect: null }];
  await render();
  await until(() => expect(button("No AI plan")).toBeDefined());
  expect(button("No AI plan")?.textContent).not.toContain("OpenCode");
  expect(host.textContent).not.toContain("Without an AI plan");
  expect(recheck).not.toHaveBeenCalled();
  expect(action).not.toHaveBeenCalled();
});

it("keeps OpenCode download, activation and model review separate on the no-plan route", async () => {
  desktop = true;
  const absent: Provider = {
    ...missing,
    id: "opencode",
    name: "OpenCode",
    before_connect: warning,
    fix: { kind: "install", label: "Install OpenCode", url: "https://example.invalid/setup" },
  };
  others = [absent];
  openState = { ...initial, baseline, switch_busy: false };
  await render();
  await until(() => expect(button("No AI plan")?.textContent).toContain("Set up OpenCode"));
  await click("No AI plan");
  expect(host.textContent).toContain("Choose Get OpenCode to review the download.");
  expect(button("Get OpenCode")?.getAttribute("class")).toContain("bg-accent ");
  expect(button("Set upOpenCode")?.getAttribute("class")).not.toContain("bg-accent ");
  await click("Get OpenCode");
  expect(host.textContent).toContain("117.4 MB");
  expect(manageOpen).not.toHaveBeenCalled();
  confirm.mockResolvedValueOnce(false).mockResolvedValue(true);
  await click("Download 2.4.5");
  expect(manageOpen).not.toHaveBeenCalled();
  manageOpen.mockImplementationOnce(
    async () => (openState = { ...openState, revision: "saved", copies: [baseline] }),
  );
  await click("Download 2.4.5");
  await until(() => expect(button("Use 2.4.5")).toBeDefined());
  expect(host.textContent).toContain("OpenCode is downloaded. Choose a copy to use on this Mac.");
  expect(host.textContent).not.toContain("Choose Get OpenCode");
  expect(manageOpen).toHaveBeenCalledExactlyOnceWith({ action: "download", ...baseline });
  manageOpen.mockImplementationOnce(async () => {
    others = [{ ...absent, state: "off", fix: null }];
    return (openState = { ...openState, revision: "chosen", selected: baseline.digest });
  });
  await click("Use 2.4.5");
  await until(() => expect(button("Check OpenCode models")).toBeDefined());
  expect(manageOpen).toHaveBeenLastCalledWith({ action: "use", digest: baseline.digest, revision: "saved" });
  expect(rpc.mock.calls.map(([name]) => name)).not.toContain("providers.connect");
  expect(onReady).not.toHaveBeenCalled();
});

it("restores OpenCode transfer progress on return and stops only this attempt in Hindi", async () => {
  prefs.set({ ...initialPrefs, language: "hi" });
  desktop = true;
  others = [{ ...missing, id: "opencode", name: "OpenCode", before_connect: warning }];
  openState = {
    ...initial,
    baseline,
    download: { ...download, version: baseline.version, total: baseline.bytes },
  };
  manageOpen.mockImplementationOnce(
    async () =>
      (openState = {
        ...openState,
        download: null,
        download_recovery: { outcome: "cancelled", release: baseline },
      }),
  );
  await render();
  await until(() => expect(button("डाउनलोड रद्द करें")).toBeDefined());
  expect(bars(host)).toHaveLength(1);
  await click("डाउनलोड रद्द करें");
  await until(() => expect(host.textContent).toContain("OpenCode 2.4.5 का डाउनलोड रद्द हो गया।"));
  expect(manageOpen).toHaveBeenCalledExactlyOnceWith({ action: "cancel", id: download.id });
  expect(action).not.toHaveBeenCalled();
});

it("keeps a managed OpenCode release check in view when the owner returns", async () => {
  desktop = true;
  others = [{ ...missing, id: "opencode", name: "OpenCode", before_connect: warning }];
  vi.stubGlobal("sessionStorage", { getItem: (key: string) => (key.endsWith(".plan") ? "opencode" : null) });
  openState = {
    ...initial,
    baseline,
    switch_busy: false,
    release_check: { ...initial.release_check, outcome: "checking" },
  };
  await render();
  await until(() => expect(button("Back")).toBeDefined());
  await until(() => expect(button("Get OpenCode")).toBeDefined());
  expect(button("Back")?.getAttribute("disabled")).not.toBeNull();
  expect(manageOpen).not.toHaveBeenCalled();
});

it("prevents a second cancellation before OpenCode reports the transfer has stopped", async () => {
  desktop = true;
  others = [{ ...missing, id: "opencode", name: "OpenCode", before_connect: warning }];
  openState = {
    ...initial,
    baseline,
    switch_busy: false,
    download: { ...download, version: baseline.version },
  };
  manageOpen.mockImplementationOnce(async () => openState);
  await render();
  await until(() => expect(button("Cancel download")).toBeDefined());
  await click("Cancel download");
  await until(() => expect(button("Cancelling download…")).toBeDefined());
  expect(button("Cancel download")).toBeUndefined();
  expect(manageOpen).toHaveBeenCalledExactlyOnceWith({ action: "cancel", id: download.id });
});
