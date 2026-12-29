import { act, type ReactNode } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, expect, it, vi } from "vitest";
import { createComposerMore, type ComposerMore } from "@/features/chat/composer-more";
import { AskScreen, DockScreenDestination } from "@/features/chat/ask-screen";
import { toast } from "@/kit";
import { Document, dispatch } from "./fake-dom";

const platform = vi.hoisted(() => ({ mac: false }));

vi.mock("@/engine", () => ({ useWorkspace: () => ({ id: "one", name: "Test" }) }));
vi.mock("@/shell/commands", () => ({ useCommands: () => [] }));
vi.mock("@/kit/format", () => ({ isMac: false }));
vi.mock("@/i18n", () => ({
  t: (key: string, values?: Record<string, string>) =>
    key.replace(/\{(\w+)\}/g, (match, field: string) => values?.[field] ?? match),
}));
vi.mock("@/kit", async () => ({
  ...(await import("@/kit/store")),
  get isMac() {
    return platform.mac;
  },
  toast: vi.fn(),
  Button: ({ children, onClick }: React.ComponentProps<"button">) => (
    <button onClick={onClick}>{children}</button>
  ),
  IconButton: ({ label, onClick }: { label: string; onClick: () => void }) => (
    <button onClick={onClick}>{label}</button>
  ),
  Dialog: ({ children, actions, about }: { children: ReactNode; actions: ReactNode; about: ReactNode }) => (
    <div>
      {about}
      {children}
      {actions}
    </div>
  ),
}));

afterEach(() => {
  platform.mac = false;
  vi.clearAllMocks();
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

async function mount(
  available: boolean,
  shortcut = false,
  prompt = false,
  decodeError = false,
  more?: ComposerMore,
) {
  vi.useFakeTimers();
  const page = Object.assign(new Document(), { hasFocus: vi.fn(() => true) });
  const decode = vi.fn(async () => {});
  if (decodeError) decode.mockRejectedValueOnce(new Error());
  const exportImage = vi.fn((done: (blob: Blob) => void) => done(new Blob(["flattened"])));
  const create = page.createElement.bind(page);
  const draw = vi.fn();
  const cover = vi.fn();
  page.createElement = (name) => {
    const node = create(name);
    if (name === "canvas")
      Object.assign(node, {
        getContext: () => ({ drawImage: draw, fillRect: cover }),
        toBlob: exportImage,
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
      decode = decode;
    },
  );
  const host = page.createElement("div");
  page.body.appendChild(host);
  const root = createRoot(host as unknown as HTMLElement);
  const render = (destination?: { agent: string; server: string } | null, disabled = false) =>
    act(async () =>
      root.render(
        <DockScreenDestination value={destination}>
          <AskScreen more={more} shortcut={shortcut} prompt={prompt} disabled={disabled} attach={attach} />
        </DockScreenDestination>,
      ),
    );
  const click = async (name: string) => {
    const button = host.find((node) => node.tagName === "BUTTON" && node.textContent === name)[0]!;
    expect(button).toBeDefined();
    await act(async () => void dispatch(host, button, "click", { button: 0 }));
  };
  await render();
  await act(async () => vi.advanceTimersByTimeAsync(1));
  return {
    host,
    invoke,
    draw,
    cover,
    attach,
    click,
    render,
    page,
    decode,
    exportImage,
    close: () => act(() => root.unmount()),
  };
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

it.each([false, true])(
  "drops a preview on focus loss without adding it to the draft (Mac %s)",
  async (mac) => {
    platform.mac = mac;
    const screen = await mount(true, true);
    expect(screen.host.textContent).toContain("Add to message");
    await act(async () => void window.dispatchEvent(new Event("blur")));
    expect(screen.host.textContent).not.toContain("Add to message");
    expect(screen.attach).not.toHaveBeenCalled();
    expect(screen.invoke).toHaveBeenCalledOnce();
    await screen.close();
  },
);

it("discards a pending dock capture when access changes and reviews the next destination", async () => {
  const screen = await mount(true);
  await screen.render({ agent: "Meera", server: "Studio server" });
  const capture = Promise.withResolvers<number[]>();
  screen.invoke.mockReturnValueOnce(capture.promise);
  await screen.click("Ask about screen");
  expect(screen.invoke).toHaveBeenCalledExactlyOnceWith("select_screen");

  await screen.render(null);
  expect(screen.host.textContent).toBe("");
  await screen.render({ agent: "Ira", server: "Workshop server" });
  await act(async () => capture.resolve([1, 2, 3]));
  expect(screen.draw).not.toHaveBeenCalled();
  expect(screen.attach).not.toHaveBeenCalled();
  expect(screen.host.textContent).not.toContain("Add to message");

  await screen.click("Ask about screen");
  expect(screen.host.textContent).toContain("Agent: Ira");
  expect(screen.host.textContent).toContain("Server: Workshop server");
  expect(screen.host.textContent).toContain("Workspace: Test");
  expect(screen.attach).not.toHaveBeenCalled();
  await screen.click("Add to message");
  expect(screen.attach).toHaveBeenCalledOnce();
  expect(screen.invoke.mock.calls).toEqual([["select_screen"], ["select_screen"]]);
  await screen.close();
});

it("allows the picker to take focus but never opens its result in the background", async () => {
  const screen = await mount(true);
  const capture = Promise.withResolvers<number[]>();
  screen.invoke.mockReturnValueOnce(capture.promise);
  await screen.click("Ask about screen");
  await act(async () => void window.dispatchEvent(new Event("blur")));
  await act(async () => capture.resolve([1, 2, 3]));
  expect(screen.host.textContent).toContain("Switching windows discards this selection and question.");
  await screen.click("Discard");

  screen.page.hasFocus.mockReturnValue(false);
  await screen.click("Ask about screen");
  screen.page.hasFocus.mockReturnValue(true);
  screen.page.hidden = true;
  await screen.click("Ask about screen");
  expect(screen.decode).toHaveBeenCalledOnce();
  expect(screen.host.textContent).not.toContain("Add to message");
  expect(screen.attach).not.toHaveBeenCalled();
  await screen.close();
});

it("drops pixels on a brief app switch during decode even if focus returns", async () => {
  const screen = await mount(true);
  const decode = Promise.withResolvers<void>();
  screen.decode.mockReturnValueOnce(decode.promise);
  await screen.click("Ask about screen");
  expect(screen.decode).toHaveBeenCalledOnce();
  await act(async () => void window.dispatchEvent(new Event("blur")));
  await act(async () => void window.dispatchEvent(new Event("focus")));
  await act(async () => decode.resolve());
  expect(screen.draw).not.toHaveBeenCalled();
  expect(screen.attach).not.toHaveBeenCalled();
  await screen.close();
});

it.each(["hidden", "disabled", "unfocused"])("cancels a pending export when %s", async (reason) => {
  const screen = await mount(true, true);
  let finish!: (blob: Blob) => void;
  screen.exportImage.mockImplementationOnce((done) => {
    finish = done;
  });
  await screen.click("Add to message");
  if (reason === "hidden") {
    screen.page.hidden = true;
    await act(async () => void document.dispatchEvent(new Event("visibilitychange")));
    screen.page.hidden = false;
  } else if (reason === "disabled") {
    await screen.render(undefined, true);
    await screen.render();
  } else {
    screen.page.hasFocus.mockReturnValue(false);
  }
  await act(async () => finish(new Blob(["late"])));
  expect(screen.attach).not.toHaveBeenCalled();
  expect(screen.host.textContent).not.toContain("Add to message");
  expect(screen.invoke).toHaveBeenCalledExactlyOnceWith("take_screen_selection");
  await screen.close();
});

it.each([
  ["Win32", "press Tab to switch screens before dragging"],
  ["Linux x86_64", "unlocked local X11 session"],
])("shows %s recovery and waits for a new explicit selection", async (platform, guidance) => {
  const screen = await mount(true);
  vi.stubGlobal("navigator", { platform });
  screen.invoke.mockRejectedValueOnce(new Error());
  await screen.click("Ask about screen");
  expect(screen.host.textContent).toContain(guidance);
  expect(screen.invoke).toHaveBeenCalledExactlyOnceWith("select_screen");
  expect(screen.draw).not.toHaveBeenCalled();
  await screen.click("Select an area again");
  expect(screen.draw).toHaveBeenCalledOnce();
  expect(screen.attach).not.toHaveBeenCalled();
  await screen.close();
});

it("does not attach a late export after the dock changes directly to another agent", async () => {
  const screen = await mount(true);
  await screen.render({ agent: "Meera", server: "Studio" });
  await screen.click("Ask about screen");
  let finish!: (blob: Blob) => void;
  screen.exportImage.mockImplementationOnce((done) => {
    finish = done;
  });
  await screen.click("Add to message");
  await screen.render({ agent: "Ira", server: "Studio" });
  await act(async () => finish(new Blob(["late"])));
  expect(screen.attach).not.toHaveBeenCalled();
  expect(screen.host.textContent).not.toContain("Add to message");
  await screen.click("Ask about screen");
  expect(screen.host.textContent).toContain("Agent: Ira");
  await screen.close();
});

it("offers a manual retry for a broken shortcut image without claiming the selection expired", async () => {
  const screen = await mount(true, true, false, true);
  expect(screen.invoke).toHaveBeenCalledExactlyOnceWith("take_screen_selection");
  expect(toast).not.toHaveBeenCalled();
  expect(screen.host.textContent).toContain("unlocked local X11 session");
  expect(screen.draw).not.toHaveBeenCalled();
  await screen.click("Select an area again");
  expect(screen.invoke.mock.calls).toEqual([["take_screen_selection"], ["select_screen"]]);
  expect(screen.draw).toHaveBeenCalledOnce();
  expect(screen.attach).not.toHaveBeenCalled();
  await screen.close();
});

it.each(["exception", "empty"])("keeps review usable after a canvas export failure (%s)", async (failure) => {
  const screen = await mount(true, true);
  screen.exportImage.mockImplementationOnce((done) => {
    if (failure === "exception") throw new Error();
    done(new Blob());
  });
  await screen.click("Add to message");
  expect(screen.attach).not.toHaveBeenCalled();
  expect(toast).toHaveBeenCalledWith("Could not prepare this image. Select a smaller area.");
  expect(screen.host.textContent).toContain("Add to message");
  await screen.click("Add to message");
  expect(screen.attach).toHaveBeenCalledOnce();
  expect(screen.invoke).toHaveBeenCalledExactlyOnceWith("take_screen_selection");
  await screen.close();
});

it("rounds a reverse drag outwards over every touched pixel in a scaled preview", async () => {
  const screen = await mount(true, true);
  const canvas = screen.host.find((node) => node.tagName === "CANVAS")[0]!;
  Object.assign(canvas, {
    width: Number(canvas.getAttribute("width")),
    height: Number(canvas.getAttribute("height")),
    getBoundingClientRect: () => ({ left: 10, top: 5, width: 16, height: 8 }),
    setPointerCapture: vi.fn(),
    hasPointerCapture: () => true,
  });
  const drag = (type: string, clientX: number, clientY: number) =>
    act(
      async () =>
        void dispatch(screen.host, canvas, type, {
          isPrimary: true,
          button: 0,
          pointerId: 1,
          clientX,
          clientY,
        }),
    );
  await drag("pointerdown", 22.25, 10.25);
  await drag("pointerup", 13.75, 7.75);
  // The 32 x 16 image needs the full [7, 25) by [5, 11) cover.
  expect(screen.cover).toHaveBeenLastCalledWith(7, 5, 18, 6);
  await screen.click("Add to message");
  expect(screen.attach).toHaveBeenCalledOnce();
  await screen.close();
});

it("keeps the focused shortcut and More bound to the same screen review and drops both on access loss", async () => {
  const more = createComposerMore();
  const screen = await mount(true, false, false, false, more);
  const shortcuts = () => screen.host.find((el) => el.getAttribute("data-screen-selection") !== null);
  expect(shortcuts()).toHaveLength(1);
  expect(shortcuts()[0]!.getAttribute("hidden")).not.toBeNull();
  expect(screen.invoke).not.toHaveBeenCalled();
  const item = more.items.get().screen!;
  await act(async () => item.onSelect!());
  expect(screen.invoke).toHaveBeenCalledOnce();
  await screen.click("Discard");
  await screen.click("Ask about screen");
  expect(screen.invoke).toHaveBeenCalledTimes(2);
  await screen.render(null);
  expect(shortcuts()).toHaveLength(0);
  expect(more.items.get().screen).toBeUndefined();
  item.onSelect!();
  expect(screen.invoke).toHaveBeenCalledTimes(2);
  expect(screen.attach).not.toHaveBeenCalled();
  await screen.close();
});
