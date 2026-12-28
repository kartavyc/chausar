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
  automatic_checks: { on: boolean; revision: number } | null;
  available: string | null;
  offer: number | null;
  prepared: number | null;
  restart_later: boolean;
};
type Args = { action: string; consent?: { on: boolean; revision: number }; offer?: number };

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
      state = { ...state, automatic_checks: { on: args.consent.on, revision: args.consent.revision + 1 } };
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
