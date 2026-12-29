import { act, type ReactNode } from "react";
import { createRoot } from "react-dom/client";
import { expect, it, vi } from "vitest";
import { ExportReview } from "@/features/content/video-export";
import { dispatch, Document } from "./fake-dom";

const render = vi.hoisted(() => vi.fn());
vi.mock("@/shell/role", () => ({ useCan: () => () => true }));
vi.mock("@/engine", async (original) => ({
  ...(await original<typeof import("@/engine")>()),
  useEngine: () => ({}),
  useWorkspace: () => ({ id: "shop" }),
  useAction: (op: string) => ({ mutate: (input: unknown) => render(op, input) }),
  useOp: (op: string, { version }: { version: number }, opts: { enabled?: boolean }) => {
    if (opts.enabled === false) return {};
    if (op !== "content.project_get") throw new Error(op);
    return {
      data: {
        id: "tea",
        kind: "video",
        version,
        title: "Sunday tea",
        body: {
          tracks: [],
          captions: {
            burn_in: false,
            cues: [{ start_ms: 0, end_ms: 950, text: version === 2 ? "₹499" : "₹549" }],
          },
        },
      },
    };
  },
}));
vi.mock("@tanstack/react-query", async (original) => ({
  ...(await original<typeof import("@tanstack/react-query")>()),
  useQueries: () => [],
  useQuery: () => ({ data: { width: 320, height: 480, png_base64: "" } }),
}));
vi.mock("@/kit", async (original) => ({
  ...(await original<typeof import("@/kit")>()),
  Dialog: ({ children, actions }: { children: ReactNode; actions: ReactNode }) => (
    <>
      {children}
      {actions}
    </>
  ),
}));

it("pins the opened cut across saves and exports only the chosen version and framing", async () => {
  const page = new Document();
  // React restores a controlled radio group together after a click.
  Object.assign(page.documentElement, {
    querySelectorAll: () =>
      page.body.find((el) => el.tagName === "INPUT" && "type" in el && el.type === "radio"),
  });
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  vi.stubGlobal("document", page);
  vi.stubGlobal("window", Object.assign(new EventTarget(), { HTMLIFrameElement: class {} }));
  page.defaultView = window;
  const root = createRoot(page.body as unknown as HTMLElement);
  const editor = { pause: vi.fn(), caption: vi.fn() };
  const show = (version: number) =>
    act(() => root.render(<ExportReview id="tea" version={version} preset="portrait" editor={editor} />));
  async function click(name: string, radio = false) {
    const target = page.body.find((el) =>
      radio
        ? el.tagName === "INPUT" && el.getAttribute("aria-label") === name
        : el.tagName === "BUTTON" && el.textContent === name,
    )[0];
    expect(target, name).toBeDefined();
    await act(() => {
      if (radio) Object.assign(target!, { checked: true });
      dispatch(page.body, target!, "click");
    });
  }
  try {
    await show(3);
    await click("Review cut");
    expect(editor.pause).toHaveBeenCalledOnce();
    await click("Compare with version 2");
    expect(page.body.textContent).toContain("₹499");
    expect(page.body.textContent).toContain("₹549");
    expect(page.body.textContent.match(/Fix this caption/g)).toHaveLength(1);
    await click("Export version 2", true);
    expect(page.body.textContent).not.toContain("Fix this caption");
    await click("Show only version 3");
    expect(page.body.textContent).not.toContain("₹499");
    expect(page.body.textContent).toContain("Export version 3");
    await show(4);
    expect(page.body.textContent).toContain("A newer version is available");
    expect(page.body.textContent).not.toContain("Fix this caption");
    await click("Compare with version 2");
    await click("Export version 2", true);
    expect(render).not.toHaveBeenCalled();
    await click("Export version 2");
    expect(render.mock.calls).toEqual([
      ["content.render", { project_id: "tea", version: 2, preset: "portrait", format: "mp4" }],
    ]);
    expect(editor.caption).not.toHaveBeenCalled();
  } finally {
    await act(() => root.unmount());
    vi.unstubAllGlobals();
  }
});
