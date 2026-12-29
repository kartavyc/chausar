import { act, type ReactNode } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, expect, it, vi } from "vitest";
import { useWindowReview } from "@/features/computer/window-review";
import { Document, dispatch } from "./fake-dom";

const call = vi.hoisted(() => vi.fn());
vi.mock("@/engine", () => ({ useCall: () => call, useHas: () => true, asError: (e: Error) => e }));
vi.mock("@/i18n", () => ({ t: (s: string) => s }));
vi.mock("@/kit", () => ({
  Button: ({ onClick, children }: { onClick: () => void; children: ReactNode }) => (
    <button onClick={onClick}>{children}</button>
  ),
  ErrorNote: ({ error }: { error: Error }) => <span>{error.message}</span>,
}));

afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllGlobals();
  call.mockReset();
});

const reply = {
  instance: "review_window_unique",
  window: { app: "Notes", title: "Draft\u202e\nin progress", id: 14 },
};

async function mount() {
  vi.useFakeTimers();
  const page = new Document();
  const view = Object.assign(new EventTarget(), {
    document: page,
    HTMLIFrameElement: class {},
    setTimeout,
    clearTimeout,
  });
  page.defaultView = view;
  vi.stubGlobal("window", view);
  vi.stubGlobal("document", page);
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  const host = page.createElement("div");
  page.body.appendChild(host);
  const root = createRoot(host as unknown as HTMLElement);
  let result!: ReturnType<typeof useWindowReview>;
  function Panel({ app, ready }: { app: string; ready: boolean }) {
    result = useWindowReview(app, 9, ready);
    return result.panel(false);
  }
  const render = (app = "process", ready = true) =>
    act(async () => root.render(<Panel app={app} ready={ready} />));
  await render();
  return {
    host,
    render,
    value: () => result,
    blur: () => act(async () => void view.dispatchEvent(new Event("blur"))),
    click: (index = 0) =>
      act(async () => {
        const button = host.find((node) => node.tagName === "BUTTON")[index]!;
        expect(button).toBeDefined();
        dispatch(host, button, "click", { button: 0 });
      }),
    close: () => act(() => root.unmount()),
  };
}

it("reviews only on demand and drops expired or changed reviews without granting app access", async () => {
  call.mockResolvedValue(reply);
  const panel = await mount();
  expect(call).not.toHaveBeenCalled();
  await panel.click();
  expect(call).toHaveBeenCalledWith("computer.review_window", { instance: "process", revision: 9 });
  expect(panel.host.textContent).toContain("Draft in progress");
  expect(panel.host.textContent).toContain("#14");
  expect(panel.value().instance).toBe(reply.instance);
  const before = panel.value();
  await panel.blur();
  expect(before.current()).toBe(false);
  expect(panel.value().blocked).toBe(true);
  expect(panel.value().instance).toBeUndefined();
  expect(panel.host.textContent).not.toContain("Draft");
  await panel.click();
  await act(async () => vi.advanceTimersByTimeAsync(60_000));
  expect(panel.value().blocked).toBe(true);
  await panel.click();
  await panel.render("other");
  expect(panel.value().instance).toBeUndefined();
  await panel.click();
  await panel.render("other", false);
  expect(panel.value().blocked).toBe(true);
  await panel.click(1);
  expect(panel.value().instance).toBe("other");
  await panel.close();
});

it("ignores a late title and recovers after an ambiguous target", async () => {
  const wait = Promise.withResolvers<typeof reply>();
  call
    .mockReturnValueOnce(wait.promise)
    .mockRejectedValueOnce(new Error("Ambiguous"))
    .mockResolvedValue(reply);
  const panel = await mount();
  await panel.click();
  await panel.blur();
  await act(async () => wait.resolve(reply));
  expect(panel.value().blocked).toBe(true);
  expect(panel.host.textContent).not.toContain("Draft");
  await panel.click();
  expect(panel.host.textContent).toContain("Ambiguous");
  expect(panel.value().instance).toBeUndefined();
  await panel.click();
  expect(panel.value().instance).toBe(reply.instance);
  expect(panel.host.textContent).not.toContain("Ambiguous");
  await panel.close();
});
