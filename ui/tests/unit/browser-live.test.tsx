import { act, useEffect } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { Tab } from "@/contracts";
import { useForeground } from "@/features/browser/foreground";
import { useLocationConsent } from "@/features/browser/location";

type Signal = { kind: string; workspace_id: string };
const listeners = new Set<(s: Signal) => void>();
const call = vi.fn();
vi.mock("@/engine", () => ({
  useCall: () => call,
  useHas: () => true,
  useWorkspace: () => ({ id: "sample" }),
  useSignal: (_: string, f: (s: Signal) => void) => {
    useEffect(() => {
      listeners.add(f);
      return () => void listeners.delete(f);
    }, [f]);
  },
}));
vi.mock("@/i18n", () => ({ t: (s: string) => s }));
vi.mock("@/kit", () => ({ toast: vi.fn() }));

const origin = "http://127.0.0.1:8000";
const tab = { id: "one", url: origin, agent_id: "agent" } as Tab;
const device = { getCurrentPosition: vi.fn() };
const roots = new Set<ReturnType<typeof createRoot>>();
beforeEach(() => {
  call.mockReset();
  device.getCurrentPosition.mockReset();
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  vi.stubGlobal("navigator", { geolocation: device });
  vi.stubGlobal("document", Object.assign(new EventTarget(), { hidden: false }));
  vi.stubGlobal(
    "window",
    Object.assign(new EventTarget(), { setInterval, clearInterval, HTMLIFrameElement: class {} }),
  );
});
afterEach(async () => {
  await act(() => {
    for (const root of roots) root.unmount();
  });
  roots.clear();
  vi.unstubAllGlobals();
});

// Mount real React effects in Node. The probe renders no DOM children, so the
// container only needs the document's event target and an HTML element name.
async function mount<T>(useView: () => T) {
  const host = Object.assign(new EventTarget(), { nodeType: 1, tagName: "DIV", ownerDocument: document });
  const root = createRoot(host as unknown as HTMLElement);
  roots.add(root);
  let view: T;
  function Probe() {
    const value = useView();
    useEffect(() => {
      view = value;
    });
    return null;
  }
  const render = () => act(() => root.render(<Probe />));
  await render();
  return {
    get: () => view,
    render,
    unmount: () =>
      act(() => {
        roots.delete(root);
        root.unmount();
      }),
  };
}

async function signal(kind: string) {
  await act(() => {
    for (const listener of listeners) listener({ kind, workspace_id: "sample" });
  });
}

it.each(["signal", "picture"])(
  "drops queued input on a new document (%s) and returns only the old lease",
  async (change) => {
    const pending = Promise.withResolvers<{ lease: string }>();
    call.mockResolvedValue({ lease: "second" }).mockReturnValueOnce(pending.promise);
    let documentId = "old";
    const view = await mount(() => useForeground(tab.id, documentId));
    await act(() => {
      view.get().send(["press"], true);
      view.get().send(["release"]);
      view.get().send(["text"]);
    });
    expect(call).toHaveBeenCalledExactlyOnceWith("browser.foreground", {
      tab: tab.id,
      document: "old",
      lease: undefined,
      events: ["press"],
    });
    if (change === "signal") await signal("navigated");
    else {
      documentId = "new";
      await view.render();
    }
    await act(async () => {
      pending.resolve({ lease: "first" });
    });
    expect(call).toHaveBeenCalledTimes(2);
    expect(call).toHaveBeenLastCalledWith("browser.foreground", {
      tab: tab.id,
      lease: "first",
      release: true,
    });
    expect(view.get().active).toBe(false);
    documentId = "new";
    await view.render();
    await act(() => {
      view.get().send(["press"], true);
      view.get().send(["release"]);
    });
    expect(call).toHaveBeenLastCalledWith("browser.foreground", {
      tab: tab.id,
      document: "new",
      lease: "second",
      events: ["release"],
    });
  },
);

function location() {
  const status = { origin, request: "request" as string | null, grant: null as string | null };
  const answers: string[] = [];
  call.mockImplementation(async (op, input) => {
    if (op === "browser.location_answer") {
      answers.push(input.choice);
      status.grant = input.choice === "remember" ? "grant" : null;
      if (input.choice !== "revoke") status.request = null;
    }
    return { ...status };
  });
  return { status, answers };
}
const useConsent = () => useLocationConsent(tab, origin);
const fix = () =>
  device.getCurrentPosition.mock.lastCall![0]({ coords: { latitude: 0, longitude: 0, accuracy: 10 } });

it.each(["hide", "navigate", "unmount"])("discards a late position after %s", async (change) => {
  const { answers } = location();
  const view = await mount(useConsent);
  await act(() => {
    void view.get().answer("once");
  });
  expect(device.getCurrentPosition).toHaveBeenCalledTimes(1);
  if (change === "hide") {
    await act(() => {
      Object.assign(document, { hidden: true });
      document.dispatchEvent(new Event("visibilitychange"));
    });
    await act(() => {
      void view.get().answer("remember");
    });
    expect(device.getCurrentPosition).toHaveBeenCalledTimes(1);
    Object.assign(document, { hidden: false });
  } else if (change === "navigate") await signal("navigated");
  else await view.unmount();
  await act(fix);
  expect(answers).toEqual([]);
});

it("only reuses a grant in the consenting view and drops a pending fix when another view revokes it", async () => {
  const { status, answers } = location();
  const first = await mount(useConsent);
  const second = await mount(useConsent);
  await act(() => {
    void first.get().answer("remember");
  });
  await act(fix);
  expect(answers).toEqual(["remember"]);
  status.request = "next";
  await signal("location");
  expect(first.get().busy).toBe(true);
  expect(second.get().busy).toBe(false);
  expect(device.getCurrentPosition).toHaveBeenCalledTimes(2);
  await act(() => second.get().answer("revoke"));
  await signal("location");
  expect(first.get().busy).toBe(false);
  await act(fix);
  expect(answers).toEqual(["remember", "revoke"]);
});

it("only the view that remembered the grant revokes it on leaving", async () => {
  const { answers } = location();
  const first = await mount(useConsent);
  await act(() => {
    void first.get().answer("remember");
  });
  await act(fix);
  const second = await mount(useConsent);
  expect(second.get().grant).toBe("grant");
  await second.unmount();
  expect(answers).toEqual(["remember"]);
  await first.unmount();
  expect(answers).toEqual(["remember", "revoke"]);
  expect(call).toHaveBeenLastCalledWith("browser.location_answer", {
    tab: tab.id,
    origin,
    agent_id: tab.agent_id,
    grant: "grant",
    choice: "revoke",
  });
});
