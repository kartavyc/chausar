import { act, type ReactNode } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { Provider } from "@/engine";
import { CodexCopies } from "@/features/ai/codex-copies";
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
  expect(mutate).toHaveBeenCalledExactlyOnceWith({ action: "check", hourly: true });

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
  expect(mutate).toHaveBeenLastCalledWith({ action: "check", hourly: false });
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
  expect(mutate).toHaveBeenCalledExactlyOnceWith({
    action: "download",
    version: latest.version,
    sha256: latest.sha256,
  });
});
