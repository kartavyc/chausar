import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, expect, it, vi } from "vitest";
import { Document, dispatch } from "./fake-dom";

afterEach(() => {
  vi.unstubAllGlobals();
  vi.resetModules();
});

it.each([false, true])("offers a safe, window-only recovery choice in Hindi (dock %s)", async (compact) => {
  const host = { url: "http://127.0.0.1:4600", token: "fixture-local", platform: "desktop" };
  const document = new Document();
  const location = new URL("http://tauri.localhost/" + (compact ? "?compact=1&recover=1" : "?recover=1"));
  const replaceState = vi.fn();
  const view = Object.assign(new EventTarget(), {
    location,
    document,
    history: { state: null, replaceState },
    __CHAUSAR__: host,
    HTMLIFrameElement: class {},
  });
  document.defaultView = view;
  const map = new Map([["chausar.prefs", JSON.stringify({ language: "hi" })]]);
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  vi.stubGlobal("document", document);
  vi.stubGlobal("window", view);
  vi.stubGlobal("localStorage", {
    getItem: (k: string) => map.get(k) ?? null,
    setItem: (k: string, v: string) => map.set(k, v),
    removeItem: (k: string) => map.delete(k),
  });
  const { addServer, boot, currentServer, servers } = await import("@/engine/servers");
  const remote = addServer({ url: "https://studio.example.test", token: "fixture-member" });
  addServer({ ...host, url: "http://127.0.0.1:4601", name: "This computer" }, false);
  boot();
  const saved = servers.get();
  const { RecoverWindow, Attempt } = await import("@/shell/connection");
  const container = document.createElement("div");
  document.body.appendChild(container);
  const root = createRoot(container as unknown as HTMLElement);
  try {
    await act(async () =>
      root.render(
        <>
          <RecoverWindow saved={saved.servers} />
          <Attempt status={{ state: "connecting", since: null, attempt: 6, paused: true }} />
        </>,
      ),
    );
    expect(container.textContent).toContain("कोई कंप्यूटर चुनें");
    expect(container.textContent).toContain("रोक दिया गया है");
    expect(container.textContent).not.toMatch(/fixture|4601/);
    const buttons = container.find((e) => e.tagName === "BUTTON");
    expect(buttons).toHaveLength(2);
    expect(currentServer(saved)).toBeNull();
    const studio = buttons.find((b) => b.textContent === "studio.example.test")!;
    const raw = map.get("chausar.servers")!;
    map.set("chausar.servers", JSON.stringify({ current: null, servers: [] }));
    await act(async () => {
      dispatch(container, studio, "click", { button: 0 });
    });
    expect(currentServer(saved)).toBeNull();
    expect(replaceState).not.toHaveBeenCalled();
    expect(container.find((e) => e.getAttribute("role") === "alert")).toHaveLength(1);
    map.set("chausar.servers", raw);
    await act(async () => {
      dispatch(container, studio, "click", { button: 0 });
    });
    expect(currentServer(saved)).toEqual(remote);
    expect(map.get("chausar.servers")).toBe(raw);
    expect(replaceState).toHaveBeenCalledWith(expect.anything(), "", compact ? "/?compact=1" : "/");
  } finally {
    await act(async () => root.unmount());
  }
});
