import { act, type ReactNode } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, expect, it, vi } from "vitest";
import { AskScreen } from "@/features/chat/ask-screen";
import { Document, dispatch } from "./fake-dom";

vi.mock("@/engine", () => ({ useWorkspace: () => ({ id: "one", name: "Test" }) }));
vi.mock("@/shell/commands", () => ({ useCommands: () => [] }));
vi.mock("@/kit/format", () => ({ isMac: false }));
vi.mock("@/i18n", () => ({ t: (key: string) => key }));
vi.mock("@/kit", () => ({
  isMac: false,
  toast: vi.fn(),
  Button: ({ children, onClick }: React.ComponentProps<"button">) => (
    <button onClick={onClick}>{children}</button>
  ),
  IconButton: ({ label, onClick }: { label: string; onClick: () => void }) => (
    <button onClick={onClick}>{label}</button>
  ),
  Dialog: ({ children, actions }: { children: ReactNode; actions: ReactNode }) => (
    <div>
      {children}
      {actions}
    </div>
  ),
}));

afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

async function mount(available: boolean, shortcut = false, prompt = false) {
  vi.useFakeTimers();
  const page = new Document();
  const create = page.createElement.bind(page);
  const draw = vi.fn();
  page.createElement = (name) => {
    const node = create(name);
    if (name === "canvas")
      Object.assign(node, {
        getContext: () => ({ drawImage: draw }),
        toBlob: (done: (blob: Blob) => void) => done(new Blob(["flattened"])),
      });
    return node;
  };
  const invoke = vi.fn(async (_name: string) => [1, 2, 3]);
  const attach = vi.fn();
  const view = Object.assign(new EventTarget(), {
    document: page,
    HTMLIFrameElement: class {},
    setTimeout,
    clearTimeout,
    __TAURI__: { core: { invoke } },
    __CHAUSAR_SCREEN_PICKER__: available,
    __CHAUSAR_SCREEN__: shortcut,
  });
  page.defaultView = view;
  vi.stubGlobal("window", view);
  vi.stubGlobal("document", page);
  vi.stubGlobal("navigator", { platform: "Linux x86_64" });
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  vi.stubGlobal(
    "Image",
    class {
      naturalWidth = 32;
      naturalHeight = 16;
      async decode() {}
    },
  );
  const host = page.createElement("div");
  page.body.appendChild(host);
  const root = createRoot(host as unknown as HTMLElement);
  const click = async (name: string) => {
    const button = host.find((node) => node.tagName === "BUTTON" && node.textContent === name)[0]!;
    expect(button).toBeDefined();
    await act(async () => void dispatch(host, button, "click", { button: 0 }));
  };
  await act(async () =>
    root.render(<AskScreen shortcut={shortcut} prompt={prompt} disabled={false} attach={attach} />),
  );
  await act(async () => vi.advanceTimersByTimeAsync(1));
  return { host, invoke, draw, attach, click, close: () => act(() => root.unmount()) };
}

it("does not offer an unsupported picker or consume a selection even with a startup flag", async () => {
  const screen = await mount(false, true);
  expect(screen.host.textContent).toBe("");
  expect(screen.invoke).not.toHaveBeenCalled();
  await screen.close();
});

it("takes a global selection once and only attaches the canvas export with explicit consent", async () => {
  const screen = await mount(true, true);
  expect(screen.invoke.mock.calls).toEqual([["take_screen_selection"]]);
  expect(screen.draw).toHaveBeenCalledOnce();
  expect(screen.attach).not.toHaveBeenCalled();
  await screen.click("Add to message");
  expect(screen.attach).toHaveBeenCalledOnce();
  const file = screen.attach.mock.calls[0]![0] as File;
  expect(file.type).toBe("image/png");
  expect(await file.text()).toBe("flattened");
  expect(screen.invoke).toHaveBeenCalledOnce();
  await screen.close();
});

it("cancels and discards locally without retrying or calling Mac permission controls", async () => {
  const screen = await mount(true);
  screen.invoke.mockResolvedValueOnce([]);
  await screen.click("Ask about screen");
  expect(screen.draw).not.toHaveBeenCalled();
  await screen.click("Ask about screen");
  await screen.click("Discard");
  expect(screen.invoke.mock.calls).toEqual([["select_screen"], ["select_screen"]]);
  expect(screen.attach).not.toHaveBeenCalled();
  await screen.close();
});

it("waits for an explicit area selection in the tray conversation", async () => {
  const screen = await mount(true, false, true);
  expect(screen.invoke).not.toHaveBeenCalled();
  expect(screen.attach).not.toHaveBeenCalled();
  await screen.click("Select an area");
  expect(screen.invoke.mock.calls).toEqual([["select_screen"]]);
  await screen.click("Discard");
  expect(screen.attach).not.toHaveBeenCalled();
  await screen.close();
});

it("drops a preview on focus loss without adding it to the draft", async () => {
  const screen = await mount(true, true);
  expect(screen.host.textContent).toContain("Add to message");
  await act(async () => void window.dispatchEvent(new Event("blur")));
  expect(screen.host.textContent).not.toContain("Add to message");
  expect(screen.attach).not.toHaveBeenCalled();
  expect(screen.invoke).toHaveBeenCalledOnce();
  await screen.close();
});
