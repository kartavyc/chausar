import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { act, type ReactNode } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { DesktopUpdates } from "@/features/settings/desktop-updates";
import { prefs } from "@/kit/prefs";
import { dispatch, Document, type Element } from "./fake-dom";

const confirm = vi.hoisted(() => vi.fn(async () => true));
vi.mock("@/kit", async (original) => ({ ...(await original<typeof import("@/kit")>()), confirm }));
vi.mock("@/features/settings/target", () => ({
  SettingTarget: ({ children }: { children: ReactNode }) => <>{children}</>,
}));

type Status = {
  current: string;
  enabled: boolean;
  external?: "nix" | "package" | "read_only" | "manual";
  automatic_checks: { on: boolean; revision: number; download?: boolean } | null;
  downloading?: boolean;
  launch_failed?: boolean;
  available: string | null;
  offer: number | null;
  prepared: number | null;
  restart_later: boolean;
};
type Args = {
  action: string;
  consent?: { on: boolean; revision: number; download?: boolean };
  offer?: number;
};

const label = "Check for updates at launch";
const initialLanguage = prefs.get().language;
let host: Element;
let root: ReturnType<typeof createRoot>;
let state: Status;
let listener: (() => void) | undefined;
const native = vi.fn<(command: string, args: Args) => Promise<Status>>();

class DesktopDocument extends Document {
  override createElement(tag: string) {
    return Object.assign(super.createElement(tag), { closest: () => null });
  }
}

beforeEach(() => {
  const doc = new DesktopDocument();
  doc.defaultView = Object.assign(new EventTarget(), {
    document: doc,
    HTMLIFrameElement: class {},
    setInterval: (...args: Parameters<typeof setInterval>) => setInterval(...args),
    clearInterval: (...args: Parameters<typeof clearInterval>) => clearInterval(...args),
    __TAURI__: {
      core: { invoke: native },
      event: {
        listen: async (name: string, callback: () => void) => {
          expect(name).toBe("desktop-updates-changed");
          listener = callback;
          return () => {
            listener = undefined;
          };
        },
      },
    },
  });
  vi.stubGlobal("document", doc);
  vi.stubGlobal("window", doc.defaultView);
  vi.stubGlobal("HTMLFormElement", class {});
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  prefs.set((p) => ({ ...p, language: "en" }));
  host = doc.createElement("div");
  doc.body.appendChild(host);
  root = createRoot(host as unknown as HTMLElement);
  state = {
    current: "1.2.3",
    enabled: true,
    automatic_checks: { on: false, revision: 0 },
    available: null,
    offer: null,
    prepared: null,
    restart_later: false,
  };
  native.mockReset().mockImplementation(async (command, args) => {
    expect(command).toBe("desktop_update");
    if (args.action === "status") return state;
    if (args.action === "automatic_checks" && args.consent) {
      if (args.consent.revision !== state.automatic_checks?.revision) throw "preference_changed";
      state = {
        ...state,
        downloading: args.consent.on && args.consent.download === true ? state.downloading : false,
        automatic_checks: {
          on: args.consent.on,
          revision: args.consent.revision + 1,
          ...(state.automatic_checks?.download === undefined
            ? {}
            : { download: args.consent.download ?? false }),
        },
      };
      return state;
    }
    if (args.action === "install") throw "working";
    if (args.action === "download" && args.offer === state.offer) {
      state = { ...state, offer: null, prepared: 8 };
      return state;
    }
    throw new Error(`Unexpected action ${args.action}`);
  });
});

afterEach(async () => {
  await act(async () => root.unmount());
  prefs.set((p) => ({ ...p, language: initialLanguage }));
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

const render = () =>
  act(async () => {
    root.render(
      <QueryClientProvider client={new QueryClient()}>
        <DesktopUpdates />
      </QueryClientProvider>,
    );
  });
const button = (name: string) => host.find((e) => e.tagName === "BUTTON" && e.textContent === name)[0];
const toggle = () => host.find((e) => e.getAttribute("role") === "switch")[0];
const click = (element: Element) => act(async () => void dispatch(host, element, "click", { button: 0 }));
const actions = () => native.mock.calls.map(([, args]) => args).filter((args) => args.action !== "status");

describe("desktop launch update consent", () => {
  it("hides automatic checks when the build has no configured channel", async () => {
    state = { ...state, enabled: false, automatic_checks: null };
    await render();
    expect(host.textContent).toContain("This build uses manual updates.");
    expect(host.textContent).not.toContain(label);
    expect(actions()).toEqual([]);
  });

  it.each([
    ["nix", "Nix profile", "Nix प्रोफ़ाइल"],
    ["package", "system’s package manager", "पैकेज मैनेजर"],
    ["read_only", "ask your administrator", "एडमिन से पूछें"],
    ["manual", "same place you got Chausar", "जहाँ से Chausar मिला था"],
  ] as const)(
    "explains %s in both languages and hides conflicting cached controls",
    async (external, en, hi) => {
      state = {
        ...state,
        external,
        available: "1.2.4",
        prepared: 8,
        automatic_checks: { on: true, download: true, revision: 7 },
      };
      await render();
      expect(host.textContent).toContain(en);
      expect(button("Install update")).toBeUndefined();
      expect(button("Remove download")).toBeUndefined();
      expect(toggle()).toBeUndefined();
      prefs.set((p) => ({ ...p, language: "hi" }));
      await render();
      expect(host.textContent).toContain(hi);
      expect(actions()).toEqual([]);
    },
  );

  it("drops a restart wait on return to a read-only installation even if a stale download is reported", async () => {
    vi.useFakeTimers();
    state = { ...state, available: "1.2.4", prepared: 8 };
    await render();
    expect(host.textContent).toContain("until you quit Chausar");
    await click(button("Install update")!);
    await click(button("Restart when work finishes")!);
    state = { ...state, enabled: false, external: "read_only" };
    await act(async () => void window.dispatchEvent(new Event("focus")));
    expect(host.textContent).toContain("ask your administrator");
    expect(button("Stop waiting")).toBeUndefined();
    await act(async () => void (await vi.advanceTimersByTimeAsync(9000)));
    expect(actions()).toEqual([{ action: "install", version: "1.2.4", prepared: 8 }]);
  });

  it("recovers from a failed download with a fresh check and no install", async () => {
    state = { ...state, available: "1.2.4", offer: 7 };
    await render();
    native.mockImplementationOnce(async () => {
      state = { ...state, available: null, offer: null };
      throw "download";
    });
    await click(button("Download update")!);
    expect(host.textContent).toContain("Check your connection and check for updates again.");
    expect(button("Check for updates")).toBeDefined();
    expect(button("Install update")).toBeUndefined();
    expect(actions()).toEqual([{ action: "download", version: "1.2.4", offer: 7 }]);
  });

  it("shows a failed launch check without retrying until asked", async () => {
    state = { ...state, automatic_checks: { on: true, revision: 3 }, launch_failed: true };
    await render();
    expect(host.textContent).toContain("The last automatic check failed.");
    expect(actions()).toEqual([]);
    native.mockImplementationOnce(async () => (state = { ...state, launch_failed: false }));
    await click(button("Check for updates")!);
    expect(host.textContent).toContain("Chausar is up to date.");
    expect(actions()).toEqual([{ action: "check" }]);
  });

  it("withdraws the confirmation if the copy becomes managed while the dialog is open", async () => {
    state = { ...state, available: "1.2.4", prepared: 8 };
    await render();
    let decide!: (ok: boolean) => void;
    confirm.mockImplementationOnce(() => new Promise((resolve) => (decide = resolve)));
    await click(button("Install update")!);
    state = { ...state, external: "package" };
    await act(async () => listener?.());
    await act(async () => decide(true));
    expect(host.textContent).toContain("package manager");
    expect(actions()).toEqual([]);
  });

  it("shows the launch consent and its scope in Hindi", async () => {
    prefs.set((p) => ({ ...p, language: "hi" }));
    await render();
    expect(host.textContent).toContain("ऐप खोलते समय अपडेट खोजें");
    expect(host.textContent).toContain("डाउनलोड और इंस्टॉल कब करना है, यह आप तय करते हैं।");
    expect(toggle()?.getAttribute("aria-checked")).toBe("false");
  });

  it("defaults to off, saves consent explicitly and refreshes a rejected stale change", async () => {
    await render();
    expect(host.textContent).toContain(label);
    expect(toggle()?.getAttribute("aria-checked")).toBe("false");
    expect(actions()).toEqual([]);
    await click(toggle()!);
    expect(toggle()?.getAttribute("aria-checked")).toBe("true");
    state = { ...state, automatic_checks: { on: false, revision: 2 } };
    await click(toggle()!);
    expect(toggle()?.getAttribute("aria-checked")).toBe("false");
    expect(host.textContent).toContain("The update preference changed in another window.");
    expect(actions()).toEqual([
      { action: "automatic_checks", consent: { on: true, revision: 0 } },
      { action: "automatic_checks", consent: { on: false, revision: 1 } },
    ]);
  });

  it("keeps download consent separate, revocable during a background download, and revision checked", async () => {
    state = { ...state, automatic_checks: { on: false, revision: 0, download: false } };
    await render();
    expect(host.textContent).not.toContain("Download updates in the background");
    await click(toggle()!);
    const switches = () => host.find((e) => e.getAttribute("role") === "switch");
    expect(switches()[1]?.getAttribute("aria-checked")).toBe("false");
    await click(switches()[1]!);
    expect(actions()).toEqual([
      { action: "automatic_checks", consent: { on: true, revision: 0 } },
      { action: "automatic_checks", consent: { on: true, revision: 1, download: true } },
    ]);
    state = { ...state, downloading: true };
    await act(async () => listener?.());
    expect(host.textContent).toContain("Downloading and verifying the update in the background");
    await click(switches()[1]!);
    expect(actions().at(-1)).toEqual({
      action: "automatic_checks",
      consent: { on: true, revision: 2, download: false },
    });
    expect(switches()[1]?.getAttribute("aria-checked")).toBe("false");
    state = { ...state, automatic_checks: { on: true, revision: 4, download: true } };
    await click(switches()[1]!);
    expect(host.textContent).toContain("The update preference changed in another window.");
    expect(switches()[1]?.getAttribute("aria-checked")).toBe("true");
    await click(switches()[0]!);
    expect(actions().at(-1)).toEqual({ action: "automatic_checks", consent: { on: false, revision: 4 } });
    expect(host.textContent).not.toContain("Download updates in the background");
  });

  it("hides background download on older engines and never installs a prepared offer without approval", async () => {
    state = { ...state, automatic_checks: { on: true, revision: 1 }, available: "1.2.4", prepared: 8 };
    await render();
    expect(host.textContent).not.toContain("Download updates in the background");
    expect(host.textContent).toContain("Version 1.2.4 is verified and ready.");
    expect(actions()).toEqual([]);
    confirm.mockResolvedValueOnce(false);
    await click(button("Install update")!);
    expect(actions()).toEqual([]);
    expect(button("Remove download")).toBeDefined();
  });

  it("shows background download consent in Hindi", async () => {
    prefs.set((p) => ({ ...p, language: "hi" }));
    state = { ...state, automatic_checks: { on: true, revision: 1, download: false } };
    await render();
    expect(host.textContent).toContain("बैकग्राउंड में अपडेट डाउनलोड करें");
    expect(host.textContent).toContain("256 MiB");
  });

  it("keeps the latest offer, waits for an explicit download and passes the reviewed offer id", async () => {
    await render();
    let resolveOld!: (status: Status) => void;
    const old = state;
    native.mockImplementationOnce(() => new Promise((resolve) => (resolveOld = resolve)));
    await act(async () => listener?.());
    state = { ...state, available: "1.2.4", offer: 7 };
    await act(async () => listener?.());
    await act(async () => resolveOld(old));
    expect(host.textContent).toContain("Version 1.2.4 is available.");
    expect(actions()).toEqual([]);
    await click(button("Download update")!);
    expect(host.textContent).toContain("Version 1.2.4 is verified and ready.");
    expect(actions()).toEqual([{ action: "download", version: "1.2.4", offer: 7 }]);
  });

  it("never transfers an explicit wait for restart to a replacement download", async () => {
    vi.useFakeTimers();
    state = { ...state, available: "1.2.4", prepared: 8 };
    await render();
    await click(button("Install update")!);
    await click(button("Restart when work finishes")!);
    expect(button("Stop waiting")).toBeDefined();
    state = { ...state, prepared: 9 };
    await act(async () => listener?.());
    await act(async () => void (await vi.advanceTimersByTimeAsync(9000)));
    expect(button("Stop waiting")).toBeUndefined();
    expect(button("Restart when work finishes")).toBeUndefined();
    expect(actions()).toEqual([{ action: "install", version: "1.2.4", prepared: 8 }]);
  });
});
