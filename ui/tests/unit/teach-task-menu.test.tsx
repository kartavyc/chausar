import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { ComposerTools } from "@/features/chat/composer-tools";
import { Document, dispatch, type Element } from "./fake-dom";

const fixture = vi.hoisted(() => ({ ops: true }));
vi.mock("@/engine", () => ({ useHas: () => fixture.ops }));
vi.mock("@/features/chat/meetings", () => ({ useMeetingNotes: () => null }));
vi.mock("@/features/chat/teach-task", () => ({
  TeachTask: ({ adapt }: { adapt: (prompt: string) => void }) => (
    <button onClick={() => adapt("A lesson")}>Teaching dialog</button>
  ),
}));
vi.mock("@/kit", () => ({
  Button: () => null,
  Menu: ({ items }: { items: (false | null | { label: string; onSelect: () => void })[] }) => (
    <>
      {items.map(
        (item) =>
          item && (
            <button key={item.label} onClick={item.onSelect}>
              {item.label}
            </button>
          ),
      )}
    </>
  ),
}));

const suggest = { skills: [], agents: { available: [] }, references: {} } as never;
const adapt = vi.fn();
const teach = { adapt, returnTo: { current: null } };
let root: Root;
let host: Element;
const render = (value?: typeof teach) =>
  act(async () =>
    root.render(
      <ComposerTools
        suggest={suggest}
        group={false}
        sending={false}
        voiceActive={false}
        addNotes={() => {}}
        teach={value}
      />,
    ),
  );
const button = (label: string) =>
  host.find((el) => el.tagName === "BUTTON" && el.textContent === label)[0] as Element;
const click = (label: string) => act(async () => void dispatch(host, button(label), "click"));

beforeEach(() => {
  const document = new Document();
  vi.stubGlobal("document", document);
  vi.stubGlobal("window", Object.assign(new EventTarget(), { document, HTMLIFrameElement: class {} }));
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  host = document.createElement("div");
  document.body.appendChild(host);
  root = createRoot(host as never);
  fixture.ops = true;
  adapt.mockReset();
});
afterEach(async () => {
  await act(async () => root.unmount());
  vi.unstubAllGlobals();
});

it("offers teaching only where the composer allows it and the engine can save it", async () => {
  await render();
  expect(button("Teach a task")).toBeUndefined();
  fixture.ops = false;
  await render(teach);
  expect(button("Teach a task")).toBeUndefined();
});

it("keeps the open dialog through a lost connection and hands the words to the draft", async () => {
  await render(teach);
  await click("Teach a task");
  await act(async () => {});
  await render();
  expect(button("Teach a task")).toBeUndefined();
  await click("Teaching dialog");
  expect(adapt).toHaveBeenCalledExactlyOnceWith("A lesson");
  expect(button("Teaching dialog")).toBeUndefined();
});
