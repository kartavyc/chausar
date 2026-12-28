import { act, type ComponentProps, type ReactNode } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { Agent } from "@/contracts";
import { WorkspaceRules } from "@/features/agents/workspace-rules";
import { dispatch, Document, type Element } from "./fake-dom";

const { call } = vi.hoisted(() => ({ call: vi.fn() }));
vi.mock("@/engine", async (original) => ({
  ...(await original<typeof import("@/engine")>()),
  useCall: () => call,
  useHasAll: () => true,
}));
vi.mock("@/kit", async (original) => ({
  ...(await original<typeof import("@/kit")>()),
  Dialog: ({ children, actions }: { children: ReactNode; actions: ReactNode }) => (
    <div>
      {children}
      {actions}
    </div>
  ),
  Textarea: (props: ComponentProps<"textarea">) => <textarea {...props} />,
  toast: vi.fn(),
}));

let host: Element;
let root: ReturnType<typeof createRoot>;

beforeEach(() => {
  const doc = new Document();
  const view = Object.assign(new EventTarget(), { document: doc, HTMLIFrameElement: class {} });
  doc.defaultView = view;
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  vi.stubGlobal("document", doc);
  vi.stubGlobal("window", view);
  host = doc.createElement("div");
  doc.body.appendChild(host);
  root = createRoot(host as unknown as HTMLElement);
  call.mockReset();
});

afterEach(async () => {
  await act(() => root.unmount());
  vi.unstubAllGlobals();
});

const button = (name: string) => host.find((el) => el.tagName === "BUTTON" && el.textContent === name)[0]!;
const click = (name: string) => act(async () => void dispatch(host, button(name), "click", { button: 0 }));
const textarea = () =>
  Object.entries(host.find((el) => el.tagName === "TEXTAREA")[0]!).find(([name]) =>
    name.startsWith("__reactProps"),
  )?.[1] as ComponentProps<"textarea">;
const edit = (value: string) => act(() => textarea().onChange!({ target: { value } } as never));

it.each(["\r\n", "\n"])("preserves %j on disk without turning a reverted edit into a change", async (eol) => {
  const agent = { id: "press", name: "Maya", dir: "Agents/Maya" } as Agent;
  const initial = { name: "CLAUDE.md", exists: true, text: "Check." + eol + "Print.", revision: "first" };
  const saved = { ...initial, text: "Check." + eol + "Wait.", revision: "second" };
  call.mockResolvedValueOnce(initial).mockResolvedValueOnce(saved);
  await act(() => root.render(<WorkspaceRules agent={agent} disabled={false} />));
  await click("Workspace instruction file");
  expect(textarea().value).toBe("Check.\nPrint.");
  await edit("Check.\nWait.");
  await edit("Check.\nPrint.");
  expect(button("Save file").getAttribute("disabled")).not.toBeNull();
  await edit("Check.\nWait.");
  await click("Save file");
  expect(call.mock.calls).toEqual([
    ["agents.workspace_rules", { id: "press" }],
    ["agents.save_workspace_rules", { id: "press", expected: "first", text: saved.text }],
  ]);
  expect(textarea().value).toBe("Check.\nWait.");
  expect(button("Save file").getAttribute("disabled")).not.toBeNull();
});
