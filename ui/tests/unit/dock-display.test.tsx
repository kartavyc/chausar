import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { DockDisplay, useDockPlacement } from "@/features/chat/dock-display";
import type { Displays } from "@/features/chat/dock-window";
import { prefs } from "@/kit/prefs";
import { dispatch, Document, type Element } from "./fake-dom";

const language = prefs.get().language;
const first = "fixture workspace";
let host: Element;
let root: ReturnType<typeof createRoot>;
let state: Displays;
type Request = {
  action: string;
  placement: { profile: string; choice?: { revision: number; index: number } };
};
const invoke = vi.fn(async (_: string, { placement }: Request) => {
  if (placement.choice) state = { ...state, selected: placement.choice.index };
  return state;
});

class DockDocument extends Document {
  override createElement(tag: string) {
    return Object.assign(super.createElement(tag), { closest: () => null });
  }
}

beforeEach(() => {
  const doc = new DockDocument();
  doc.defaultView = Object.assign(new EventTarget(), {
    document: doc,
    HTMLIFrameElement: class {},
    __TAURI__: { core: { invoke } },
  });
  vi.stubGlobal("document", doc);
  vi.stubGlobal("window", doc.defaultView);
  vi.stubGlobal("HTMLFormElement", class {});
  vi.stubGlobal("getComputedStyle", () => ({ animationName: "none" }));
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  prefs.set((p) => ({ ...p, language: "en" }));
  host = doc.createElement("div");
  doc.body.appendChild(host);
  root = createRoot(host as unknown as HTMLElement);
  state = { revision: 4, displays: ["main", "left"], selected: 0, stale: false };
  invoke.mockClear();
});

afterEach(async () => {
  await act(async () => root.unmount());
  prefs.set((p) => ({ ...p, language }));
  vi.unstubAllGlobals();
});

function Settings({ scope = first, fixed = false }) {
  const placement = useDockPlacement(scope, fixed, "left", "small");
  return <DockDisplay {...placement} />;
}

async function move(action: () => void) {
  const before = invoke.mock.calls.length;
  await act(async () => action());
  await act(async () => {
    await vi.waitFor(() => expect(invoke).toHaveBeenCalledTimes(before + 1));
  });
}
const changed = () =>
  move(() => {
    window.dispatchEvent(new Event("chausar-dock-displays"));
  });
const radio = (name: string) =>
  host.find((e) => e.getAttribute("role") === "radio" && e.textContent === name)[0]!;
const click = (name: string) =>
  move(() => {
    dispatch(host, radio(name), "click", { button: 0 });
  });

it("sends only the reviewed ordinal and restores the same local preference on remount", async () => {
  await move(() => root.render(<Settings />));
  expect(host.find((e) => e.getAttribute("aria-label") === "Dock display")).toHaveLength(1);
  expect(radio("Use the current display").getAttribute("aria-checked")).toBe("true");
  await click("Left of main display");
  const profile = invoke.mock.calls[0]![1].placement.profile;
  expect(profile).toMatch(/^[a-f0-9]{64}$/);
  expect(invoke).toHaveBeenLastCalledWith("agent_dock", {
    action: "place",
    placement: { side: "left", size: "small", profile, choice: { revision: 4, index: 2 } },
  });
  expect(radio("Left of main display").getAttribute("aria-checked")).toBe("true");
  await move(() => root.render(<Settings key="again" />));
  expect(invoke.mock.calls.at(-1)![1].placement.profile).toBe(profile);
  expect(invoke.mock.calls.at(-1)![1].placement.choice).toBeUndefined();
  await click("Use the current display");
  expect(invoke.mock.calls.at(-1)![1].placement.choice).toEqual({ revision: 4, index: 0 });
  await move(() => root.render(<Settings key="other" scope="other workspace" />));
  expect(invoke.mock.calls.at(-1)![1].placement.profile).not.toBe(profile);
});

it("hides a single display and refreshes on unplug and reconnect without writing a new preference", async () => {
  state = { ...state, displays: ["main"] };
  await move(() => root.render(<Settings />));
  expect(host.textContent).toBe("");
  state = { ...state, revision: 5, displays: ["main", "right", "right"], selected: -1 };
  await changed();
  expect(host.textContent).toContain("Right of main display (display 2)");
  expect(host.textContent).toContain("Right of main display (display 3)");
  expect(host.find((e) => e.getAttribute("role") === "status")[0]?.textContent).toContain("reconnects");
  state = { ...state, revision: 6, displays: [], selected: -1 };
  await changed();
  expect(host.textContent).toBe("");
  prefs.set((p) => ({ ...p, language: "hi" }));
  state = { ...state, revision: 7, displays: ["main", "above"], selected: 2 };
  await changed();
  expect(host.textContent).toContain("डॉक की स्क्रीन");
  expect(radio("मुख्य स्क्रीन के ऊपर").getAttribute("aria-checked")).toBe("true");
  expect(invoke.mock.calls.every(([, args]) => !args.placement.choice)).toBe(true);
});

it("keeps dedicated agent windows and web pages out of native placement", async () => {
  await act(async () => root.render(<Settings fixed />));
  window.dispatchEvent(new Event("chausar-dock-displays"));
  Object.assign(window, { __TAURI__: undefined });
  await act(async () => root.render(<Settings />));
  expect(invoke).not.toHaveBeenCalled();
  expect(host.textContent).toBe("");
});

it("follows keyboard focus and keeps the native choice if the menu changed during a move", async () => {
  await move(() => root.render(<Settings />));
  const group = host.find((e) => e.getAttribute("role") === "radiogroup")[0]!;
  await move(() => {
    dispatch(host, group, "keydown", { key: "ArrowDown" });
    dispatch(host, radio("Main display"), "focusin");
  });
  expect(invoke.mock.calls.at(-1)![1].placement.choice).toEqual({ revision: 4, index: 1 });
  expect(radio("Main display").getAttribute("aria-checked")).toBe("true");
  invoke.mockResolvedValueOnce({ ...state, revision: 5, displays: ["main", "below"], stale: true });
  await click("Left of main display");
  expect(radio("Main display").getAttribute("aria-checked")).toBe("true");
  expect(radio("Below main display").getAttribute("aria-checked")).toBe("false");
});
