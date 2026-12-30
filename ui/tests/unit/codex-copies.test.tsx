import { act, type ReactNode } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { Provider } from "@/engine";
import { CodexCopies } from "@/features/ai/codex-copies";
import { OpenCodeCopies } from "@/features/ai/opencode-copies";
import { prefs } from "@/kit/prefs";
import { dispatch, Document } from "./fake-dom";

const { mutate, confirm, read } = vi.hoisted(() => ({ mutate: vi.fn(), confirm: vi.fn(), read: vi.fn() }));
const pinned = { version: "0.181.0", sha256: "ab".repeat(32), bytes: 100 };
const latest = { version: "0.182.0", sha256: "cd".repeat(32), bytes: 200 };
const checked = Date.UTC(2026, 0, 2, 12);
const profile = { state: "ready", connected: true } as Provider;
const initial = {
  revision: "fixture",
  copies: [pinned],
  selected: pinned.sha256,
  system_found: true,
  available: null as typeof latest | null,
  release_check: { hourly: false, last_checked_at: null, next_check_at: null, outcome: "never" },
};
let program: object;
let person: { role: string; device_id?: string };
let page: Document;
let root: Root;

vi.mock("@tanstack/react-query", () => ({ useQueryClient: () => ({ invalidateQueries: vi.fn() }) }));
vi.mock("@/engine", () => ({
  useAction: () => ({ mutate, reset: vi.fn() }),
  useCurrentServer: () => ({ url: "http://127.0.0.1:4680" }),
  useHas: () => true,
  useOp: (name: string, _: object, options?: { enabled: boolean }) => {
    if (options?.enabled === false) return {};
    read(name);
    return { data: name === "people.me" ? person : program };
  },
}));
vi.mock("@/kit", () => ({
  Button: ({
    children,
    onClick,
    disabled,
  }: {
    children: ReactNode;
    onClick: () => void;
    disabled?: boolean;
  }) => (
    <button disabled={disabled} onClick={onClick}>
      {children}
    </button>
  ),
  Dialog: ({ children, title }: { children: ReactNode; title: string }) => (
    <div role="dialog" aria-label={title}>
      {children}
    </div>
  ),
  ErrorNote: () => null,
  IconButton: () => null,
  Progress: () => null,
  confirm,
  toast: vi.fn(),
}));

const oldPrefs = prefs.get();
beforeEach(() => {
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  page = new Document();
  vi.stubGlobal("document", page);
  vi.stubGlobal("window", { HTMLIFrameElement: class {} });
  page.defaultView = window;
  root = createRoot(page.body as never);
  program = initial;
  person = { role: "owner" };
  prefs.set({ ...oldPrefs, language: "en" });
  vi.clearAllMocks();
});

afterEach(async () => {
  await act(() => root.unmount());
  prefs.set(oldPrefs);
  vi.unstubAllGlobals();
});

const render = () => act(() => root.render(<CodexCopies p={profile} />));
async function click(label: string) {
  const button = page.body.find((e) => e.tagName === "BUTTON" && e.textContent === label)[0];
  expect(button, label).toBeDefined();
  await act(async () => void dispatch(page.body, button!, "click", { button: 0 }));
}

it("offers a local owner an explicit opt-in and uses the host receipt for Hindi status and opt-out", async () => {
  await render();
  await click("Manage Codex");
  expect(page.body.textContent).toContain("No release check has finished yet.");
  expect(mutate).not.toHaveBeenCalled();
  await click("Turn on hourly checks");
  expect(mutate).toHaveBeenCalledExactlyOnceWith(
    { action: "check", hourly: true },
    { onError: expect.any(Function) },
  );

  program = {
    ...initial,
    release_check: {
      hourly: true,
      last_checked_at: checked,
      next_check_at: checked + 7200000,
      outcome: "failed",
    },
  };
  prefs.set({ ...oldPrefs, language: "hi" });
  await render();
  expect(page.body.textContent).toContain("पिछली जाँच");
  expect(page.body.textContent).toContain("संस्करण की पिछली जाँच पूरी नहीं हो सकी।");
  expect(page.body.textContent).toContain("अगली जाँच का समय");
  await click("हर घंटे जाँच बंद करें");
  expect(mutate).toHaveBeenLastCalledWith(
    { action: "check", hourly: false },
    { onError: expect.any(Function) },
  );
});

it("does not expose release controls or request status for a paired owner", async () => {
  person = { role: "owner", device_id: "fixture-device" };
  await render();
  expect(page.body.textContent).toBe("");
  expect(read).not.toHaveBeenCalledWith("providers.codex_status");
  expect(mutate).not.toHaveBeenCalled();
});

it("reviews the exact offered version before a download and leaves selection separate", async () => {
  program = { ...initial, available: latest };
  confirm.mockResolvedValueOnce(false).mockResolvedValueOnce(true);
  await render();
  await click("Manage Codex");
  expect(page.body.textContent).toContain("Chausar copy · 0.181.0");
  await click("Download 0.182.0");
  expect(confirm).toHaveBeenCalledWith(expect.objectContaining({ title: "Download Codex 0.182.0?" }));
  expect(mutate).not.toHaveBeenCalled();
  await click("Download 0.182.0");
  expect(mutate).toHaveBeenCalledExactlyOnceWith(
    { action: "download", version: latest.version, sha256: latest.sha256 },
    { onError: expect.any(Function) },
  );
});

it.each([
  ["cancelled", "Codex 0.182.0 का डाउनलोड रद्द हो गया।"],
  ["failed", "Codex 0.182.0 का डाउनलोड पूरा नहीं हो सका।"],
  ["interrupted", "Codex 0.182.0 का डाउनलोड बीच में रुक गया।"],
])("offers a reviewed download retry in Hindi after a %s attempt", async (outcome, message) => {
  prefs.set({ ...oldPrefs, language: "hi" });
  program = { ...initial, available: latest, download_recovery: { release: latest, outcome } };
  confirm.mockResolvedValueOnce(true);
  await render();
  await click("Codex सँभालें");
  expect(page.body.textContent).toContain(message);
  expect(page.body.textContent).toContain("Chausar की प्रति · 0.181.0");
  expect(mutate).not.toHaveBeenCalled();
  await click("फिर से डाउनलोड करें");
  expect(confirm).toHaveBeenCalledWith(expect.objectContaining({ title: "Codex 0.182.0 डाउनलोड करें?" }));
  expect(mutate).toHaveBeenCalledExactlyOnceWith(
    { action: "download", version: latest.version, sha256: latest.sha256 },
    { onError: expect.any(Function) },
  );
});

it("asks for a new release check if the offer is stale and labels a replacement as a new download", async () => {
  const recovery = { release: latest, outcome: "interrupted" };
  program = {
    ...initial,
    available: latest,
    download_recovery: recovery,
    release_check: { ...initial.release_check, outcome: "interrupted" },
  };
  await render();
  await click("Manage Codex");
  expect(page.body.textContent).toContain("You can keep using the current Codex copy.");
  expect(page.body.textContent).not.toContain("Retry download");
  expect(page.body.textContent).not.toContain("Download 0.182.0");
  await click("Check again");
  expect(mutate).toHaveBeenCalledExactlyOnceWith({ action: "check" }, { onError: expect.any(Function) });

  const replacement = { ...latest, sha256: "ef".repeat(32) };
  program = { ...initial, available: replacement, download_recovery: recovery };
  await render();
  expect(page.body.textContent).not.toContain("Retry download");
  expect(page.body.textContent).toContain("Download 0.182.0");
});

it.each(["en", "hi"] as const)(
  "keeps the current copy during work and binds a later switch to the saved login in %s",
  async (language) => {
    const hi = language === "hi";
    prefs.set({ ...oldPrefs, language });
    const p = {
      ...profile,
      account: "Mira · Studio",
      continuity: {
        revision: "studio-only",
        expires_soon: false,
        in_use: false,
        waiting: true,
        backup: false,
      },
    };
    const draw = () => act(() => root.render(<CodexCopies p={p} />));
    const use = hi ? "0.182.0 इस्तेमाल करें" : "Use 0.182.0";
    const system = hi ? "सिस्टम की प्रति इस्तेमाल करें" : "Use system copy";
    program = { ...initial, copies: [pinned, latest], switch_busy: true };
    await draw();
    await click(hi ? "Codex सँभालें" : "Manage Codex");
    expect(page.body.textContent).toContain(hi ? "Codex व्यस्त है" : "Codex is busy");
    const continuity = hi
      ? "दूसरी प्रति डाउनलोड करने से संदेश नहीं रुकेंगे"
      : "Downloading another copy won’t pause messages";
    expect(page.body.textContent).toContain(continuity);
    for (const name of [use, system]) {
      const button = page.body.find((e) => e.tagName === "BUTTON" && e.textContent === name)[0];
      expect(button).toBeDefined();
      expect(button!.getAttribute("disabled")).not.toBeNull();
    }
    expect(mutate).not.toHaveBeenCalled();
    program = { ...initial, copies: [pinned, latest], switch_busy: false };
    await draw();
    expect(page.body.textContent).not.toContain(continuity);
    expect(mutate).not.toHaveBeenCalled();
    confirm.mockResolvedValueOnce(false).mockResolvedValueOnce(true).mockResolvedValueOnce(true);
    await click(use);
    const words = confirm.mock.calls[0]![0].about;
    expect(words).toContain("Mira · Studio");
    expect(words).toContain(hi ? "इस कनेक्शन के लिए काम रुका है" : "Work is waiting for this connection");
    expect(mutate).not.toHaveBeenCalled();
    await click(use);
    expect(mutate.mock.calls[0]![0]).toEqual({
      action: "use",
      sha256: latest.sha256,
      revision: "fixture",
      reviewed_connection: "studio-only",
    });
    await click(system);
    expect(mutate.mock.calls[1]![0]).toEqual({
      action: "use_system",
      revision: "fixture",
      reviewed_connection: "studio-only",
    });
  },
);

it.each(["en", "hi"] as const)(
  "reviews a busy switch once and can withdraw that exact choice in %s",
  async (language) => {
    const hi = language === "hi";
    prefs.set({ ...oldPrefs, language });
    const p = {
      ...profile,
      account: "Studio · Mira",
      continuity: {
        revision: "reviewed",
        in_use: true,
        waiting: false,
        backup: false,
        expires_soon: false,
      },
    };
    const draw = () => act(() => root.render(<CodexCopies p={p} />));
    const library = { ...initial, copies: [pinned, latest], switch_busy: true, switch_review: "current" };
    program = { ...library, switch_review: "accounts" };
    await draw();
    await click(hi ? "Codex सँभालें" : "Manage Codex");
    const use = hi ? "0.182.0 इस्तेमाल करें" : "Use 0.182.0";
    expect(page.body.textContent).toContain(hi ? "अभी प्रति चुन लें" : "Choose a copy now");
    confirm.mockResolvedValueOnce(false).mockResolvedValueOnce(true);
    await click(use);
    expect(confirm.mock.calls[0]![0].about).toContain("Studio · Mira");
    expect(confirm.mock.calls[0]![0].about).toContain(hi ? "उसी खाते" : "same sign-in");
    expect(mutate).not.toHaveBeenCalled();
    await click(use);
    expect(mutate).toHaveBeenCalledExactlyOnceWith(
      {
        action: "use",
        sha256: latest.sha256,
        revision: initial.revision,
        reviewed_connection: "reviewed",
        switch_review: "accounts",
      },
      { onError: expect.any(Function) },
    );
    const pending = { id: "change-1", sha256: latest.sha256, needs_review: false };
    program = { ...library, pending_switch: pending };
    await draw();
    expect(page.body.textContent).toContain(
      hi ? "कतार के संदेश Codex 0.182.0" : "waiting messages will use Codex 0.182.0",
    );
    expect(page.body.textContent).not.toContain("change-1");
    program = { ...library, switch_busy: false, pending_switch: { ...pending, needs_review: true } };
    await draw();
    expect(page.body.textContent).toContain(hi ? "खाता जाँच लें" : "Check the copy and account");
    expect(mutate).toHaveBeenCalledTimes(1);
    confirm.mockResolvedValueOnce(true);
    await click(hi ? "मौजूदा प्रति रखें" : "Keep current copy");
    expect(mutate.mock.calls[1]![0]).toEqual({
      action: "cancel_switch",
      id: "change-1",
      revision: initial.revision,
      switch_review: "current",
      reviewed_connection: "reviewed",
    });
  },
);

it.each(["en", "hi"] as const)(
  "keeps the manual check separate and reviews automatic downloads with a withdrawal control in %s",
  async (language) => {
    const hi = language === "hi";
    prefs.set({ ...oldPrefs, language });
    const off = { ...initial.release_check, preference: "", automatic_downloads: false };
    program = { ...initial, release_check: off };
    await render();
    await click(hi ? "Codex सँभालें" : "Manage Codex");
    const enable = hi ? "अपने आप डाउनलोड चालू करें" : "Turn on automatic downloads";
    expect(page.body.textContent).not.toContain(enable);
    expect(mutate).not.toHaveBeenCalled();
    await click(hi ? "अपडेट खोजें" : "Check for updates");
    expect(mutate.mock.calls[0]![0]).toEqual({ action: "check" });
    await click(hi ? "हर घंटे जाँच चालू करें" : "Turn on hourly checks");
    expect(mutate.mock.calls[1]![0]).toEqual({ action: "check", hourly: true, preference: "" });
    const on = { ...off, hourly: true, preference: "first", next_check_at: checked };
    program = { ...initial, release_check: on };
    await render();
    confirm.mockResolvedValueOnce(false).mockResolvedValueOnce(true);
    await click(enable);
    expect(mutate).toHaveBeenCalledTimes(2);
    expect(confirm.mock.calls[0]![0].about).toContain("512 MiB");
    expect(confirm.mock.calls[0]![0].about).toContain(hi ? "पाँच" : "five copies");
    await click(enable);
    expect(mutate.mock.calls[2]![0]).toEqual({
      action: "automatic_downloads",
      preference: "first",
      enabled: true,
      revision: initial.revision,
    });

    const auto = { ...on, preference: "next", automatic_downloads: true };
    program = { ...initial, release_check: auto, switch_busy: true };
    await render();
    expect(page.body.textContent).toContain(hi ? "पहले Codex का काम" : "Scheduled updates wait");
    program = {
      ...initial,
      release_check: auto,
      download: { automatic: true, id: "active", version: latest.version, received: 1000000, total: 2000000 },
    };
    await render();
    expect(page.body.textContent).toContain(
      hi ? "Codex 0.182.0 अपने आप डाउनलोड हो रहा है" : "Automatic download of Codex 0.182.0",
    );
    expect(page.body.textContent).toContain(hi ? "2.0 में से 1.0 एमबी" : "1.0 of 2.0 MB");
    await click(hi ? "डाउनलोड रद्द करें" : "Cancel download");
    expect(mutate.mock.calls[3]![0]).toEqual({ action: "cancel", id: "active" });
    await click(hi ? "अपने आप डाउनलोड बंद करें" : "Turn off automatic downloads");
    expect(mutate.mock.calls[4]![0]).toEqual({
      action: "automatic_downloads",
      preference: "next",
      enabled: false,
      revision: initial.revision,
    });
    program = { ...initial, release_check: on, available: latest, copies: [pinned, latest] };
    await render();
    expect(page.body.textContent).toContain(hi ? "डाउनलोड हो चुका है" : "Already downloaded");
    expect(page.body.textContent).toContain(hi ? "Chausar की प्रति · 0.181.0" : "Chausar copy · 0.181.0");
    expect(mutate).toHaveBeenCalledTimes(5);
  },
);

it("keeps download consent unavailable on a system copy and an older checks-only host", async () => {
  const checks = { ...initial.release_check, hourly: true };
  program = { ...initial, release_check: checks };
  await render();
  await click("Manage Codex");
  expect(page.body.textContent).not.toContain("Turn on automatic downloads");
  program = {
    ...initial,
    selected: null,
    release_check: { ...checks, automatic_downloads: false, preference: "seen" },
  };
  await render();
  expect(page.body.textContent).toContain("Hourly checks will run when a Chausar copy is selected.");
  expect(page.body.textContent).not.toContain("Turn on automatic downloads");
  expect(mutate).not.toHaveBeenCalled();
});

it("reviews OpenCode updates separately from switching and binds rollback to the connected account", async () => {
  const first = { version: "2.4.5", bytes: 117366346, digest: "ab".repeat(32) };
  const next = { version: "2.901.0", bytes: 120000000, digest: "cd".repeat(64) };
  const account = {
    ...profile,
    id: "opencode",
    continuity: { revision: "connected", in_use: false, waiting: false, backup: false, expires_soon: false },
  };
  program = {
    ...initial,
    baseline: first,
    copies: [first, next],
    selected: next.digest,
    available: next,
    switch_busy: false,
    release_check: {
      ...initial.release_check,
      hourly: true,
      automatic_downloads: false,
      preference: "seen",
      outcome: "succeeded",
    },
  };
  await act(() => root.render(<OpenCodeCopies p={account} />));
  await click("Manage OpenCode");
  expect(read).toHaveBeenCalledWith("providers.opencode_status");
  expect(page.body.textContent).toContain("SHA-512");
  expect(page.body.textContent).toContain("Disconnect OpenCode");
  expect(mutate).not.toHaveBeenCalled();
  confirm.mockResolvedValueOnce(false).mockResolvedValue(true);
  await click("Turn on automatic downloads");
  expect(confirm.mock.calls.at(-1)?.[0].about).toContain("from npm");
  expect(mutate).not.toHaveBeenCalled();
  await click("Turn on automatic downloads");
  expect(mutate).toHaveBeenLastCalledWith(
    { action: "automatic_downloads", enabled: true, preference: "seen", revision: "fixture" },
    { onError: expect.any(Function) },
  );
  await click("Use 2.4.5");
  expect(mutate).toHaveBeenLastCalledWith(
    { action: "use", digest: first.digest, revision: "fixture", reviewed_connection: "connected" },
    { onError: expect.any(Function) },
  );
});

it("does not read the OpenCode library on a paired device", async () => {
  person = { role: "owner", device_id: "fixture-device" };
  await act(() => root.render(<OpenCodeCopies p={profile} />));
  expect(read).not.toHaveBeenCalledWith("providers.opencode_status");
  expect(page.body.textContent).toBe("");
});
