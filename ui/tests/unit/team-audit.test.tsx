import { act, type ReactNode } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { TeamAudit } from "@/features/settings/team-audit";
import { prefs } from "@/kit/prefs";
import { Document, dispatch, type Element } from "./fake-dom";

const state = vi.hoisted(() => ({
  call: vi.fn(),
  workspace: "workshop",
  scope: { own_only: false, limit: 500 } as { own_only: boolean; limit: number } | null,
}));
vi.mock("@/engine", () => ({
  useCall: () => state.call,
  useOp: () => ({ data: state.scope }),
  useCurrentServer: () => ({ id: "host" }),
  useWorkspace: () => ({ id: state.workspace }),
  asError: (error: Error) => error,
}));
vi.mock("@/kit", () => ({
  Section: ({ children }: { children: ReactNode }) => <section>{children}</section>,
  ErrorNote: ({ error }: { error: Error }) => <span>{error.message}</span>,
  Waiting: () => null,
  Button: ({ children, onClick }: { children: ReactNode; onClick: () => void }) => (
    <button onClick={onClick}>{children}</button>
  ),
}));

let root: Root;
let host: Element;
const click = vi.fn();
const render = () => act(async () => root.render(<TeamAudit />));
async function press(name: string) {
  const button = host.find((e) => e.tagName === "BUTTON" && e.textContent === name)[0];
  if (!button) throw new Error(host.textContent);
  await act(async () => void dispatch(host, button, "click"));
}
beforeEach(() => {
  const document = new Document();
  const create = document.createElement.bind(document);
  document.createElement = (name) => Object.assign(create(name), name === "a" ? { click } : {});
  vi.stubGlobal("document", document);
  vi.stubGlobal("window", Object.assign(new EventTarget(), { document, HTMLIFrameElement: class {} }));
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  host = document.createElement("div");
  document.body.appendChild(host);
  root = createRoot(host as never);
  state.call.mockReset();
  state.scope = { own_only: false, limit: 500 };
  state.workspace = "workshop";
  click.mockReset();
});
afterEach(async () => {
  await act(async () => root.unmount());
  prefs.set((p) => ({ ...p, language: "en" }));
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

it("saves only on request and continues with the returned position after an error", async () => {
  const create = vi.spyOn(URL, "createObjectURL").mockReturnValue("blob:download");
  const jsonl = '{"seq":56}\n';
  state.call
    .mockResolvedValueOnce({ jsonl, count: 1, next_before: 56 })
    .mockRejectedValueOnce(new Error("Access changed"))
    .mockResolvedValueOnce({ jsonl: "", count: 0, next_before: null });
  await render();
  expect(state.call).not.toHaveBeenCalled();
  expect(host.textContent).toContain("by everyone");
  await press("Download audit log");
  expect(state.call).toHaveBeenCalledWith("audit.team_export", {}, expect.any(AbortSignal));
  expect(host.textContent).toContain("This file contains one event.");
  const blob = create.mock.calls[0]![0] as Blob;
  expect(await blob.text()).toBe(jsonl);
  expect(blob.type).toContain("application/x-ndjson");
  expect(click.mock.contexts[0]).toMatchObject({
    href: "blob:download",
    download: expect.stringMatching(/^chausar-team-audit-\d{4}-\d\d-\d\d\.jsonl$/),
  });
  await press("Download older events");
  expect(host.textContent).toContain("Access changed");
  await press("Download older events");
  expect(state.call).toHaveBeenLastCalledWith("audit.team_export", { before: 56 }, expect.any(AbortSignal));
  expect(host.textContent).toContain("No events");
  expect(host.textContent).not.toContain("Download older events");
  expect(click).toHaveBeenCalledTimes(1);
});

it("explains member scope in Hindi and discards a late response after switching workspaces", async () => {
  prefs.set((p) => ({ ...p, language: "hi" }));
  state.scope = { own_only: true, limit: 500 };
  const late = Promise.withResolvers<unknown>();
  state.call.mockReturnValueOnce(late.promise);
  await render();
  expect(host.textContent).toContain("इस डिवाइस");
  await press("ऑडिट लॉग डाउनलोड करें");
  state.workspace = "standalone";
  state.scope = null;
  await render();
  expect(state.call.mock.calls[0]![2].aborted).toBe(true);
  await act(async () => late.resolve({ jsonl: "{}\n", count: 1, next_before: 19 }));
  expect(click).not.toHaveBeenCalled();
  expect(host.find((e) => e.tagName === "BUTTON")).toHaveLength(0);
});
