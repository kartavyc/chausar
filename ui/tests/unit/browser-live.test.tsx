import { act, type ComponentProps, useEffect } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { Tab } from "@/contracts";
import { useLiveFrame } from "@/features/browser/stream";
import { useForeground } from "@/features/browser/foreground";
import { LiveTab } from "@/features/browser/live";
import { LocationRequest, useLocationConsent } from "@/features/browser/location";
import { dispatch, Document, type Element } from "./fake-dom";

type Signal = { kind: string; workspace_id: string; channel?: string; data?: unknown };
const listeners = new Set<(s: Signal) => void>();
const call = vi.fn();
let status = { state: "online" };
const engine = {
  call,
  getStatus: () => status,
  confirmSubscriptions: async () => true,
  onSignal: (_: string, f: (s: Signal) => void) => {
    listeners.add(f);
    return () => void listeners.delete(f);
  },
};
let shown: Tab;
let hostOwner = true;
vi.mock("@/engine", () => ({
  useCall: () => call,
  useHas: () => true,
  useHasAll: () => true,
  useWorkspace: () => ({ id: "sample" }),
  useEngine: () => engine,
  useStatus: () => status,
  useCurrentServer: () => ({ id: "local" }),
  useOp: (op: string) => ({ data: op === "people.me" ? { ...shown, host_owner: hostOwner } : shown }),
  useAction: (op: string) => ({
    mutate: (input: unknown) => void call(op, input),
    mutateAsync: (input: unknown) => call(op, input),
    isPending: false,
  }),
  useSignal: (channel: string | null, f: (s: Signal) => void) => {
    useEffect(() => {
      if (!channel) return;
      const receive = (s: Signal) => {
        if (s.channel === channel) f(s);
      };
      listeners.add(receive);
      return () => void listeners.delete(receive);
    }, [channel, f]);
  },
}));
vi.mock("@/i18n", () => ({
  t: (s: string, values?: Record<string, string>) =>
    s.replace(/\{(\w+)\}/g, (key, name: string) => values?.[name] ?? key),
}));
vi.mock("@/features/agents/use-agents", () => ({
  useAgents: () => ({ byId: new Map([["agent", { name: "Sample" }]]) }),
}));
vi.mock("@/kit", () => ({
  toast: vi.fn(),
  cx: (...names: unknown[]) => names.filter(Boolean).join(" "),
  Load: ({ query, children }: { query: { data: unknown }; children: (x: unknown) => unknown }) =>
    children(query.data),
  Button: ({ children, onClick }: ComponentProps<"button">) => <button onClick={onClick}>{children}</button>,
  IconButton: ({ label }: { label: string }) => <button aria-label={label} />,
  Input: (props: ComponentProps<"input">) => <input {...props} />,
  StateLabel: () => null,
  Status: ({ children }: ComponentProps<"span">) => <span>{children}</span>,
}));
// The parts around the picture have their own screens and no say in where focus goes.
vi.mock("@/features/browser/profile-label", () => ({
  ProfileLabel: () => null,
  useTabProfiles: () => ({ get: () => undefined, label: () => "", query: {} }),
}));
vi.mock("@/features/browser/profiles", () => ({ EditProfile: () => null }));
vi.mock("@/features/browser/teach-live", () => ({
  useTeaching: () => ({ notice: null, controls: null, active: false }),
}));
vi.mock("@/features/browser/picture", () => ({ PictureButton: () => null }));
vi.mock("@/features/browser/elements", () => ({ ElementButton: () => null }));
vi.mock("@/features/browser/ask-page", () => ({ AskPage: () => null }));
vi.mock("@/features/browser/site-reset", () => ({ SiteReset: () => null }));
vi.mock("@/features/browser/reader", () => ({ ReaderButton: () => null }));
vi.mock("@/features/browser/sites", () => ({
  AgentChanged: () => null,
  Held: () => null,
  SiteLine: () => null,
}));

const origin = "http://127.0.0.1:8000";
const tab = { id: "one", url: origin, agent_id: "agent" } as Tab;
const device = { getCurrentPosition: vi.fn() };
const roots = new Set<ReturnType<typeof createRoot>>();
beforeEach(() => {
  hostOwner = true;
  status = { state: "online" };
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

async function signal(kind: string, data?: unknown, channel = tab.id) {
  await act(() => {
    for (const listener of listeners) listener({ kind, workspace_id: "sample", channel, data });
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

it("queues a return to a tab behind its old release without delaying input on another tab", async () => {
  const firstReply = Promise.withResolvers<{ lease: string }>();
  const firstRelease = Promise.withResolvers<{ lease: string }>();
  const requests: string[] = [];
  call.mockImplementation(async (op, input) => {
    expect(op).toBe("browser.foreground");
    if (input.release) {
      requests.push(`release ${input.tab} ${input.lease}`);
      if (input.lease === "old") return firstRelease.promise;
      return { lease: "" };
    }
    requests.push(`input ${input.tab} ${input.events[0]}`);
    if (input.events[0] === "first") return firstReply.promise;
    return { lease: input.lease ?? `new-${input.tab}` };
  });

  const first = await mount(() => useForeground("one", "old-document"));
  await act(() => first.get().send(["first"], true));
  await act(() => first.get().send(["discarded"]));
  await first.unmount();

  const other = await mount(() => useForeground("two", "other-document"));
  await act(() => other.get().send(["second tab"], true));
  await other.unmount();
  const returned = await mount(() => useForeground("one", "new-document"));
  await act(() => {
    returned.get().send(["new press"], true);
    returned.get().send(["new release"]);
  });
  const beforeRelease = ["input one first", "input two second tab", "release two new-two"];
  expect(requests).toEqual(beforeRelease);
  await act(() => firstReply.resolve({ lease: "old" }));
  expect(requests).toEqual([...beforeRelease, "release one old"]);
  expect(returned.get().active).toBe(false);
  await act(() => firstRelease.resolve({ lease: "" }));
  expect(requests).toEqual([
    ...beforeRelease,
    "release one old",
    "input one new press",
    "input one new release",
  ]);
  expect(returned.get().active).toBe(true);
});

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

it("stops a pending fix when this device's location permission is withdrawn", async () => {
  const { status, answers } = location();
  const permission = Object.assign(new EventTarget(), { state: "granted" });
  vi.stubGlobal("navigator", { geolocation: device, permissions: { query: async () => permission } });
  const view = await mount(useConsent);
  await act(() => {
    void view.get().answer("remember");
  });
  await act(fix);
  status.request = "next";
  await signal("location");
  expect(device.getCurrentPosition).toHaveBeenCalledTimes(2);
  await act(() => {
    permission.state = "denied";
    permission.dispatchEvent(new Event("change"));
  });
  await act(fix);
  expect(answers).toEqual(["remember", "revoke"]);
});

function originChoice() {
  const requests = new Map<string, string>([[tab.id, "first-request"]]);
  let grant: string | null = null;
  const answers: { tab: string; choice: string; across_tabs?: boolean; position?: unknown }[] = [];
  call.mockImplementation(async (op, input) => {
    if (op === "browser.location_answer") {
      answers.push(input);
      if (input.across_tabs && input.choice === "remember") grant = "origin-grant";
      if (input.across_tabs && input.choice === "revoke") grant = null;
      if (input.choice !== "revoke") requests.delete(input.tab);
    }
    return { origin, request: requests.get(input.tab), origin_scope: { grant } };
  });
  const permission = Object.assign(new EventTarget(), { state: "granted" });
  vi.stubGlobal("navigator", { geolocation: device, permissions: { query: async () => permission } });
  return { requests, answers, permission };
}

it("uses a new reading in another visible tab after explicit opt-in and aborts when the choice is revoked", async () => {
  const { requests, answers } = originChoice();
  const first = await mount(useConsent);
  await act(() => void first.get().answer("remember", true));
  await act(fix);
  expect(answers.map(({ tab, choice, across_tabs }) => [tab, choice, across_tabs])).toEqual([
    [tab.id, "remember", true],
  ]);
  await first.unmount();
  expect(answers).toHaveLength(1);

  const secondTab = { ...tab, id: "two" };
  requests.set(secondTab.id, "second-request");
  Object.assign(document, { hidden: true });
  const second = await mount(() => useLocationConsent(secondTab, origin));
  expect(second.get().originScope?.grant).toBe("origin-grant");
  expect(device.getCurrentPosition).toHaveBeenCalledTimes(1);

  await act(() => {
    Object.assign(document, { hidden: false });
    document.dispatchEvent(new Event("visibilitychange"));
  });
  expect(device.getCurrentPosition).toHaveBeenCalledTimes(2);
  await act(() =>
    device.getCurrentPosition.mock.lastCall![0]({ coords: { latitude: 1, longitude: 2, accuracy: 4 } }),
  );
  expect(answers.at(-1)).toMatchObject({
    tab: secondTab.id,
    choice: "reuse",
    across_tabs: true,
    grant: "origin-grant",
    request: "second-request",
    position: { latitude: 1, longitude: 2, accuracy: 4 },
  });

  requests.set(secondTab.id, "third-request");
  await signal("location", {}, secondTab.id);
  expect(device.getCurrentPosition).toHaveBeenCalledTimes(3);
  const review = await mount(useConsent);
  await act(() => review.get().answer("revoke", true));
  await signal("location", {}, "browser.location");
  await act(fix);
  expect(second.get().originScope?.grant).toBeNull();
  expect(answers.map(({ choice }) => choice)).toEqual(["remember", "reuse", "revoke"]);
});

it("revokes an across-tab choice when this device withdraws its permission", async () => {
  const { requests, answers, permission } = originChoice();
  const first = await mount(useConsent);
  await act(() => void first.get().answer("remember", true));
  await act(fix);

  requests.set(tab.id, "next");
  await signal("location");
  expect(device.getCurrentPosition).toHaveBeenCalledTimes(2);
  await act(() => {
    permission.state = "denied";
    permission.dispatchEvent(new Event("change"));
  });
  await act(fix);
  expect(answers.map(({ choice, across_tabs }) => [choice, across_tabs])).toEqual([
    ["remember", true],
    ["revoke", true],
  ]);
});

it("shows the explicit opt-in and lets the owner review and revoke it without a pending request", async () => {
  const { answers } = originChoice();
  const page = new Document();
  const window = Object.assign(new EventTarget(), {
    document: page,
    setInterval,
    clearInterval,
    HTMLIFrameElement: class {},
  });
  page.defaultView = window;
  vi.stubGlobal("document", page);
  vi.stubGlobal("window", window);
  shown = { role: "owner" } as unknown as Tab;
  const host = page.createElement("div");
  page.body.appendChild(host);
  const root = createRoot(host as unknown as HTMLElement);
  roots.add(root);
  const find = (label: string) => host.find((e) => e.tagName === "BUTTON" && e.textContent === label)[0]!;
  const click = (label: string) => act(() => dispatch(host, find(label), "click"));
  await act(() => root.render(<LocationRequest tab={tab} documentId="document" />));
  expect(find("Share in this tab for five minutes")).toBeDefined();
  expect(host.textContent).toContain("Other tabs owned by Sample (agent)");
  expect(device.getCurrentPosition).not.toHaveBeenCalled();

  await click("Share across this agent’s tabs for five minutes");
  await act(fix);
  expect(host.textContent).toContain(origin);
  expect(host.textContent).toContain("Location sharing is on for this site in tabs owned by Sample (agent)");
  expect(find("Share once")).toBeUndefined();

  await click("Stop sharing location across this agent’s tabs");
  expect(host.textContent).toBe("");
  expect(answers.map(({ choice, across_tabs }) => [choice, across_tabs])).toEqual([
    ["remember", true],
    ["revoke", true],
  ]);
});

const picture = (id: string) => ({ document: id, data: id, width: 1280, height: 800 });

/** The real live tab, its stream and its input, over a document that can lose focus. */
async function live(state: "person" | "agent", clickToFocus = true) {
  shown = { ...tab, state, profile_id: "profile", title: "Sample" } as Tab;
  call.mockImplementation(async (op) => (op === "browser.foreground" ? { lease: "lease" } : {}));
  const page = new Document();
  const view = Object.assign(new EventTarget(), {
    document: page,
    setInterval,
    clearInterval,
    HTMLIFrameElement: class {},
  });
  page.defaultView = view;
  vi.stubGlobal("document", page);
  vi.stubGlobal("window", view);
  const host = page.createElement("div");
  const elsewhere = page.createElement("button");
  page.body.appendChild(host);
  page.body.appendChild(elsewhere);
  const root = createRoot(host as unknown as HTMLElement);
  roots.add(root);
  const showTab = (id: string, state: "person" | "agent" | "asked", reason?: string) =>
    act(async () => {
      shown = { ...shown, id, state, reason };
      root.render(<LiveTab key={id} id={id} />);
    });
  await showTab(tab.id, state);
  const one = (match: (e: Element) => boolean) => host.find(match)[0]!;
  const image = () => one((e) => e.tagName === "IMG");
  const surface = () => one((e) => e.getAttribute("role") === "group");
  /** A key goes wherever focus is, as it does in a browser. */
  const fire = async (type: string, target: Element, init?: object) => {
    let event!: ReturnType<typeof dispatch>;
    await act(async () => {
      event = dispatch(host, target, type, init);
    });
    return event;
  };
  const key = (type: "keydown" | "keyup", name: string, init?: object) =>
    fire(type, page.activeElement, { key: name, code: "Key" + name.toUpperCase(), keyCode: 0, ...init });
  const sent = () =>
    call.mock.calls
      .filter(
        ([op, input]) => op === (state === "person" ? "browser.input" : "browser.foreground") && input.events,
      )
      .map(([, input]) =>
        [input.document, input.events[0].type, input.events[0].key].filter(Boolean).join(" "),
      );
  await signal("frame", picture("one"));
  if (clickToFocus) {
    await fire("mousedown", image(), { button: 0, buttons: 1, detail: 1, clientX: 5, clientY: 5 });
    await fire("mouseup", image(), { button: 0, buttons: 0, detail: 1, clientX: 5, clientY: 5 });
  }
  call.mockClear();
  const button = (label: string) => one((e) => e.tagName === "BUTTON" && e.textContent === label);
  return { page, host, elsewhere, image, surface, fire, key, sent, button, showTab };
}

it("pauses on the first deliberate scroll without forwarding passive pointer motion", async () => {
  const { image, fire } = await live("agent", false);
  await fire("mousemove", image(), { buttons: 0, clientX: 10, clientY: 20 });
  expect(call).not.toHaveBeenCalled();
  await fire("wheel", image(), { clientX: 10, clientY: 20, deltaX: 0, deltaY: 50 });
  expect(call).toHaveBeenCalledExactlyOnceWith("browser.foreground", {
    tab: "one",
    document: "one",
    lease: undefined,
    events: [{ kind: "wheel", x: 10, y: 20, dx: 0, dy: 50 }],
  });
});

it("keeps the explicit hand-back on the taken tab across rapid switches", async () => {
  const { button, fire, showTab } = await live("agent");
  await fire("click", button("Take over"));
  expect(call).toHaveBeenCalledWith("browser.take", { tab: "one" });
  // The engine's durable state can arrive after the owner has opened another tab.
  await showTab("two", "agent");
  await showTab("one", "person");
  await showTab("two", "agent");
  expect(button("Take over")).toBeDefined();
  expect(button("Hand back")).toBeUndefined();
  await showTab("one", "person");
  expect(call.mock.calls.filter(([op]) => op === "browser.hand_back")).toEqual([]);
  await fire("click", button("Hand back"));
  expect(call.mock.calls.filter(([op]) => op === "browser.hand_back")).toEqual([
    ["browser.hand_back", { tab: "one" }],
  ]);
});

it.each(["person", "agent"] as const)(
  "keeps the keyboard while the picture is taken away and replaced (%s)",
  async (state) => {
    const { page, image, surface } = await live(state);
    const held = surface();
    const first = image();
    expect(page.activeElement).toBe(held);
    await signal("navigated");
    expect(held.find((e) => e.tagName === "IMG")).toEqual([]);
    expect(page.activeElement).toBe(held);
    expect(held.getAttribute("tabindex")).toBe("0");
    await signal("frame", picture("two"));
    expect(image()).not.toBe(first);
    expect(surface()).toBe(held);
    expect(page.activeElement).toBe(held);
    // A new document identity without the navigation signal first is the same case.
    const second = image();
    await signal("frame", picture("three"));
    expect(image()).not.toBe(second);
    expect(page.activeElement).toBe(held);
  },
);

it.each(["person", "agent"] as const)("types into the new document after navigation (%s)", async (state) => {
  const { key, sent } = await live(state);
  await key("keydown", "a");
  await signal("navigated");
  // Typed blind: neither sent nor saved, and not left to scroll the app either.
  expect((await key("keydown", "b")).defaultPrevented).toBe(true);
  await signal("frame", picture("two"));
  await key("keyup", "a");
  await key("keyup", "b");
  await key("keydown", "a", { repeat: true });
  expect(sent()).toEqual(["one keyDown a"]);
  await key("keydown", "c");
  await key("keyup", "c");
  expect(sent()).toEqual(["one keyDown a", "two keyDown c", "two keyUp c"]);
});

it("does not release or drag on a document that did not see the press", async () => {
  const { image, fire, key, sent } = await live("person");
  const at = { button: 0, buttons: 1, detail: 1, clientX: 5, clientY: 5 };
  await fire("mousedown", image(), at);
  await key("keydown", "a");
  await signal("frame", picture("two"));
  await fire("mousemove", image(), at);
  await fire("mouseup", image(), at);
  await key("keyup", "a");
  expect(sent()).toEqual(["one mousePressed", "one keyDown a"]);
  await fire("mousedown", image(), at);
  await fire("mouseup", image(), at);
  expect(sent().slice(2)).toEqual(["two mousePressed", "two mouseReleased"]);
});

it.each(["person", "agent"] as const)(
  "leaves a person who moved elsewhere during navigation where they are (%s)",
  async (state) => {
    const { page, elsewhere, key, sent } = await live(state);
    await signal("navigated");
    // Tab is not swallowed while there is nothing to drive, so the wait is never a trap.
    expect((await key("keydown", "Tab", { code: "Tab" })).defaultPrevented).toBe(false);
    elsewhere.focus();
    await signal("frame", picture("two"));
    expect(page.activeElement).toBe(elsewhere);
    await key("keydown", "a");
    expect(sent()).toEqual([]);
  },
);

it("keeps a requested takeover off the shared stream and uses only the host reply for input", async () => {
  const { page, host, image, fire, button, showTab } = await live("agent", false);
  await fire("click", button("Start private entry"));
  expect(call).toHaveBeenCalledWith("browser.ask_person", { tab: "one", reason: "Private entry" });
  call.mockImplementation(async (op) =>
    op === "browser.watch"
      ? { watching: false, private_frame: { ...picture("host"), origin: "https://sample.invalid" } }
      : {},
  );
  await showTab("one", "asked", "Review this page");
  expect(button("Take over")).toBeDefined();
  expect(image()).toBeDefined();
  await fire("mousedown", image(), { button: 0, buttons: 1, detail: 1, clientX: 5, clientY: 5 });
  expect(call.mock.calls.filter(([op]) => op === "browser.input" || op === "browser.foreground")).toEqual([]);
  await showTab("one", "person", "Review this page");
  expect(host.textContent).toContain("https://sample.invalid");
  expect(host.textContent).toContain("returns a blank tab");
  expect(host.find((e) => e.tagName === "INPUT")).toEqual([]);
  expect(button("Clear page and hand back")).toBeDefined();
  await signal("frame", picture("broadcast"));
  await fire("mousedown", image(), { button: 0, buttons: 1, detail: 1, clientX: 5, clientY: 5 });
  expect(call).toHaveBeenCalledWith(
    "browser.input",
    expect.objectContaining({ tab: "one", document: "host" }),
    { workspace: "sample", signal: expect.any(AbortSignal) },
  );
  await act(() => {
    page.hidden = true;
    page.dispatchEvent(new Event("visibilitychange"));
  });
  expect(image()).toBeUndefined();
  await act(() => {
    page.hidden = false;
    page.dispatchEvent(new Event("visibilitychange"));
  });
  expect(image()).toBeDefined();
  await fire("click", button("Clear page and hand back"));
  expect(call).toHaveBeenCalledWith("browser.hand_back", { tab: "one" });
  call.mockResolvedValue({ watching: true });
  await showTab("one", "agent");
  expect(image()).toBeUndefined();
  await signal("frame", picture("returned"));
  expect(image()).toBeDefined();
});

it("removes the private page on a device change and ignores an outstanding reply", async () => {
  const { host, image, showTab, button } = await live("agent", false);
  const pending = Promise.withResolvers<unknown>();
  call.mockImplementation(async (op, input) => (op === "browser.watch" && input.on ? pending.promise : {}));
  await showTab("one", "person", "");
  expect(image()).toBeUndefined();
  hostOwner = false;
  await showTab("one", "person", "");
  await act(async () => {
    pending.resolve({ watching: false, private_frame: picture("late") });
  });
  await signal("frame", picture("broadcast"));
  expect(host.textContent).toContain("Continue on the computer hosting Chausar");
  expect(image()).toBeUndefined();
  expect(button("Clear page and hand back")).toBeUndefined();
});

it("requires a fresh choice after reconnect before showing private frames or accepting input", async () => {
  const { host, image, fire, button, showTab } = await live("agent", false);
  let visit = "before";
  call.mockImplementation(async (op) =>
    op === "browser.watch" ? { watching: false, private_frame: picture(visit) } : {},
  );
  await showTab("one", "person", "Check sign-in");
  expect(image()).toBeDefined();
  call.mockClear();
  status = { state: "connecting" };
  await showTab("one", "person", "Check sign-in");
  expect(image()).toBeUndefined();
  expect(host.textContent).toContain("Connection lost");
  hostOwner = false;
  await showTab("one", "person", "Check sign-in");
  status = { state: "online" };
  hostOwner = true;
  visit = "after";
  await showTab("one", "person", "Check sign-in");
  await signal("frame", picture("stale"));
  expect(image()).toBeUndefined();
  expect(host.textContent).toContain("Your private page is hidden");
  expect(button("Clear page and hand back")).toBeUndefined();
  expect(call).not.toHaveBeenCalled();
  await fire("click", button("Show private page"));
  await fire("mousedown", image(), { button: 0, buttons: 1, detail: 1, clientX: 5, clientY: 5 });
  expect(call).toHaveBeenCalledWith("browser.input", expect.objectContaining({ document: "after" }), {
    workspace: "sample",
    signal: expect.any(AbortSignal),
  });
});

it("offers to close a lost private session without retrying checkout or handing it back", async () => {
  const { image, button, showTab, fire, host } = await live("agent", false);
  call.mockImplementation(async (op, input) => {
    if (op === "browser.watch" && input.on)
      throw { code: "not_allowed_now", data: { private_session_ended: true } };
    return {};
  });
  await showTab("one", "asked", "Check sign-in");
  expect(host.textContent).toContain("private browser session ended");
  expect(image()).toBeUndefined();
  expect(button("Take over")).toBeUndefined();
  expect(button("Try again")).toBeUndefined();
  call.mockResolvedValue({});
  await fire("click", button("Close tab"));
  expect(
    call.mock.calls.filter(([op, input]) => op !== "browser.watch" || input.on).map(([op]) => op),
  ).toEqual(["browser.watch", "browser.close"]);
});

it("keeps only one frame request open across a slow link and drops old replies on reconnect", async () => {
  vi.useFakeTimers();
  try {
    const delayed = Promise.withResolvers<unknown>();
    const starts: string[] = [];
    const polls: number[] = [];
    call.mockImplementation(async (_op, input) => {
      if (!input.on) return {};
      if (input.after !== undefined) {
        polls.push(input.after);
        return delayed.promise;
      }
      starts.push(input.viewer);
      return { watching: true, serial: 1, frame: picture("visit" + starts.length) };
    });
    const view = await mount(() => useLiveFrame({ ...tab, state: "agent" }));
    expect(view.get().frame?.document).toBe("visit1");
    await act(() => vi.advanceTimersByTimeAsync(5000));
    expect(polls).toEqual([1]);
    await signal("frame", picture("unrelated"));
    expect(view.get().frame?.document).toBe("visit1");
    status = { state: "connecting" };
    await view.render();
    expect(view.get().frame).toBeNull();
    status = { state: "online" };
    await view.render();
    expect(view.get().frame?.document).toBe("visit2");
    expect(new Set(starts).size).toBe(2);
    await act(() => delayed.resolve({ watching: true, serial: 21, frame: picture("late") }));
    expect(view.get().frame?.document).toBe("visit2");
    await signal("person_needed");
    await signal("frame", picture("late"));
    expect(view.get().frame).toBeNull();
    expect(call).toHaveBeenCalledWith(
      "browser.watch",
      { tab: "one", on: false, viewer: starts[1] },
      expect.anything(),
    );
    await view.unmount();
  } finally {
    vi.useRealTimers();
  }
});

it.each(["person", "agent"] as const)(
  "coalesces a stalled scroll and preserves key order (%s)",
  async (state) => {
    const { image, fire, key, surface } = await live(state, false);
    const pending = Promise.withResolvers<unknown>();
    call.mockReturnValueOnce(pending.promise);
    const wheel = () => fire("wheel", image(), { clientX: 7, clientY: 8, deltaX: 1, deltaY: 4 });
    for (let i = 0; i < 101; i++) await wheel();
    surface().focus();
    await key("keydown", "a");
    await key("keyup", "a");
    await wheel();
    const packets = () =>
      call.mock.calls.filter(([, input]) => input.events).map(([, input]) => input.events);
    expect(packets()).toHaveLength(1);
    await act(() => pending.resolve({ lease: "first" }));
    expect(packets()).toEqual([
      [expect.objectContaining({ dy: 4 })],
      [
        expect.objectContaining({ dx: 100, dy: 400 }),
        expect.objectContaining({ type: "keyDown", key: "a" }),
        expect.objectContaining({ type: "keyUp", key: "a" }),
        expect.objectContaining({ dy: 4 }),
      ],
    ]);
  },
);

it.each(["hide", "switch", "navigate", "handover", "disconnect"])(
  "discards queued direct input on %s while the previous press is unconfirmed",
  async (change) => {
    const { page, key, showTab } = await live("person");
    const delayed = Promise.withResolvers<unknown>();
    call.mockReturnValueOnce(delayed.promise);
    await key("keydown", "a");
    await key("keyup", "a");
    await key("keydown", "Enter");
    if (change === "hide")
      await act(() => {
        page.hidden = true;
        page.dispatchEvent(new Event("visibilitychange"));
      });
    if (change === "switch") await showTab("two", "person");
    if (change === "navigate") await signal("navigated");
    if (change === "handover") await signal("person_needed");
    if (change === "disconnect") status = { state: "connecting" };
    await act(() => delayed.resolve({ ok: true }));
    expect(call.mock.calls.filter(([op]) => op === "browser.input")).toHaveLength(1);
  },
);

it("clears private input on hand-back before the next tab record or delayed frame arrives", async () => {
  const { showTab, fire, image, button } = await live("agent", false);
  const press = Promise.withResolvers<unknown>();
  const returned = Promise.withResolvers<unknown>();
  call.mockImplementation(async (op) => {
    if (op === "browser.watch") return { watching: false, private_frame: picture("private") };
    if (op === "browser.input") return press.promise;
    if (op === "browser.hand_back") return returned.promise;
    return {};
  });
  await showTab("one", "person", "Check sign-in");
  const point = { button: 0, buttons: 1, detail: 1, clientX: 2, clientY: 3 };
  await fire("mousedown", image(), point);
  await fire("mouseup", image(), point);
  await fire("click", button("Clear page and hand back"));
  expect(image()).toBeUndefined();
  await act(() => press.resolve({ ok: true }));
  const sent = call.mock.calls.filter(([op]) => op === "browser.input");
  expect(sent).toHaveLength(1);
  expect(sent[0]?.[2].signal.aborted).toBe(true);
  await act(() => returned.resolve({ state: "agent" }));
  expect(image()).toBeUndefined();
});

it("drops a private picture in transit on hand-back from another view", async () => {
  const reply = Promise.withResolvers<unknown>();
  call.mockReturnValue(reply.promise);
  const view = await mount(() => useLiveFrame({ ...tab, state: "person", reason: "Review" }, true));
  await signal("control", { by: "agent" });
  await act(() => reply.resolve({ watching: false, private_frame: picture("late") }));
  expect(view.get().frame).toBeNull();
});

it("slows down on an unchanged private page and wakes on input", async () => {
  vi.useFakeTimers();
  try {
    call.mockResolvedValue({ watching: false, private_frame: picture("same") });
    const view = await mount(() => useLiveFrame({ ...tab, state: "person", reason: "Review" }, true));
    const frame = view.get().frame;
    await act(() => vi.advanceTimersByTimeAsync(1800));
    expect(call).toHaveBeenCalledTimes(6);
    expect(view.get().frame).toBe(frame);
    view.get().wake();
    await act(() => vi.advanceTimersByTimeAsync(1));
    expect(call).toHaveBeenCalledTimes(7);
    await view.unmount();
  } finally {
    vi.useRealTimers();
  }
});

it("discards an in-flight picture across navigation and resynchronises a still page", async () => {
  vi.useFakeTimers();
  try {
    const old = Promise.withResolvers<unknown>();
    call.mockImplementation(async (_op, input) => {
      if (!input.on) return {};
      if (input.after === 1) return old.promise;
      return input.after === 0
        ? { serial: 3, frame: picture("new") }
        : { serial: 1, frame: picture("first") };
    });
    const view = await mount(() => useLiveFrame({ ...tab, state: "agent" }));
    await act(() => vi.advanceTimersByTimeAsync(50));
    await signal("navigated");
    await act(() => old.resolve({ serial: 2, frame: picture("late") }));
    expect(view.get().frame).toBeNull();
    await act(() => vi.advanceTimersByTimeAsync(50));
    expect(view.get().frame?.document).toBe("new");
    expect(call.mock.calls.map(([, input]) => input.after)).toEqual([undefined, 1, 0]);
    await view.unmount();
  } finally {
    vi.useRealTimers();
  }
});

it.each(["agent", "person"] as const)(
  "never follows an unconfirmed press with a queued submit (%s)",
  async (state) => {
    const { key } = await live(state);
    const first = Promise.withResolvers<unknown>();
    call.mockReturnValueOnce(first.promise);
    await key("keydown", "a");
    await key("keyup", "a");
    await key("keydown", "Enter");
    await act(() => first.reject(Error()));
    expect(call.mock.calls.filter(([, input]) => input.events)).toHaveLength(1);
  },
);
