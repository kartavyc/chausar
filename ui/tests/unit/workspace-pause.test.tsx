import { act } from "react";
import { createRoot } from "react-dom/client";
import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, expect, it, vi } from "vitest";
import { WorkspacePause } from "@/features/settings/workspace-pause";
import { prefs } from "@/kit/prefs";
import { Document, dispatch } from "./fake-dom";

const { mutate, owner, status, available } = vi.hoisted(() => ({
  mutate: vi.fn(),
  owner: vi.fn(),
  status: vi.fn(),
  available: vi.fn(),
}));
vi.mock("@/engine", async (load) => ({
  ...(await load<typeof import("@/engine")>()),
  useOp: () => ({ data: status() }),
  useAction: (op: string) => ({ mutate: (input: unknown) => mutate(op, input), reset: vi.fn() }),
  useHasAll: () => available(),
  useWorkspace: () => ({ id: "ws_sample", name: "Paper studio" }),
  useCurrentServer: () => ({ id: "host" }),
}));
vi.mock("@/shell/role", async (load) => ({
  ...(await load<typeof import("@/shell/role")>()),
  useOwner: () => owner(),
}));

const original = prefs.get();
const ready = { workspace_id: "ws_sample", revision: "before", running_jobs: 0, stopped_runs: 0 };
const paused = { ...ready, revision: "now", hold: { why: "operator", since: 12000 } };

afterEach(() => {
  prefs.set(original);
  vi.unstubAllGlobals();
  vi.resetAllMocks();
});

it("keeps pause controls off older engines, members' screens and restore reviews", () => {
  const render = () => renderToStaticMarkup(<WorkspacePause />);
  available.mockReturnValue(true);
  owner.mockReturnValue(false);
  expect(render()).toBe("");
  owner.mockReturnValue(true);
  available.mockReturnValue(false);
  expect(render()).toBe("");
  expect(status).not.toHaveBeenCalled();
  available.mockReturnValue(true);
  for (const why of ["put_back", "arrived", "leaving", "left"]) {
    status.mockReturnValue({ ...ready, hold: { why } });
    expect(render()).toBe("");
  }
});

it.each([
  ["en", "Resume workspace", "retry or sync messages later"],
  ["hi", "कार्यक्षेत्र फिर शुरू करें", "संदेश सिंक कर सकती है"],
] as const)("explains rejected deliveries in %s", (language, action, warning) => {
  prefs.set({ ...original, language });
  owner.mockReturnValue(true);
  available.mockReturnValue(true);
  status.mockReturnValue(paused);
  const html = renderToStaticMarkup(<WorkspacePause />);
  expect(html).toContain(action);
  expect(html).toContain(warning);
});

it("discards a stale confirmation and sends only the reviewed revision and choice", async () => {
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  const dom = new Document();
  vi.stubGlobal("document", dom);
  vi.stubGlobal("window", Object.assign(new EventTarget(), { HTMLIFrameElement: class {} }));
  dom.defaultView = window;
  const root = createRoot(dom.body as never);
  const render = () => act(async () => root.render(<WorkspacePause />));
  const click = async (label: string) => {
    const button = dom.body.find((el) => el.tagName === "BUTTON" && el.textContent === label)[0];
    expect(button).toBeDefined();
    await act(async () => dispatch(dom.body, button!, "click"));
  };
  owner.mockReturnValue(true);
  available.mockReturnValue(true);
  try {
    status.mockReturnValue(ready);
    await render();
    await click("Pause workspace");
    expect(dom.body.textContent).toContain("Confirm pause");
    status.mockReturnValue(paused);
    await render();
    expect(dom.body.textContent).not.toContain("Confirm pause");
    await click("Resume workspace");
    expect(mutate).not.toHaveBeenCalled();
    await click("Confirm resume");
    expect(mutate).toHaveBeenCalledExactlyOnceWith("workspaces.set_paused", {
      paused: false,
      revision: "now",
    });
  } finally {
    await act(async () => root.unmount());
  }
});
