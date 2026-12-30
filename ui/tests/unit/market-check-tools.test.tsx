import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, expect, it, vi } from "vitest";
import type { McpServer } from "@/contracts";
import {
  localAccounts,
  webAccounts,
  type LocalAccount,
  type WebAccount,
} from "@/features/market/app-catalog";
import { AppProgramReview } from "@/features/market/app-program-review";
import { AppReview } from "@/features/market/app-review";
import { programOrigin, serviceProgram } from "@/features/market/app-service-routes";
import { services } from "@/features/market/app-services-index";
import { dispatch, Document } from "./fake-dom";

const call = vi.hoisted(() => vi.fn());
vi.mock("@/engine", async (load) => ({
  ...(await load<typeof import("@/engine")>()),
  useWorkspace: () => ({ id: "here", name: "Studio" }),
  useEngine: () => ({}),
  useCall: () => call,
  useOp: () => ({ data: null }),
  useAction: () => ({ mutate: call }),
  useHas: () => true,
}));
vi.mock("@/kit", async (load) => ({
  ...(await load<typeof import("@/kit")>()),
  Dialog: ({ children }: { children: React.ReactNode }) => children,
}));

const web: WebAccount = {
  id: "mcp_acorn",
  workspace_id: "here",
  name: "acorn",
  title: "catalog.acorn.example",
  origin: "import:plugin",
  transport: { kind: "http", url: "https://catalog.acorn.example/mcp", headers: {} },
  enabled: true,
  state: "added",
  tools: [],
  signed_in: false,
  own_client: false,
  created_at: 1,
  updated_at: 1,
  removal_review: "acorn-review",
};
const service = services.find((s) => s.name === "Paper")!;
const program = serviceProgram(service)!;
const local: LocalAccount = {
  ...web,
  id: "mcp_paper",
  name: "paper",
  title: "Paper",
  origin: programOrigin(program),
  transport: { kind: "stdio", command: "/Tools/paper", args: ["mcp"] },
};

afterEach(() => {
  call.mockReset();
  vi.unstubAllGlobals();
});

function mount() {
  const doc = new Document();
  doc.defaultView = Object.assign(new EventTarget(), { document: doc, HTMLIFrameElement: class {} });
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  vi.stubGlobal("document", doc);
  vi.stubGlobal("window", doc.defaultView);
  const host = doc.createElement("div");
  doc.body.appendChild(host);
  const root = createRoot(host as unknown as HTMLElement);
  const refresh = vi.fn();
  const close = vi.fn();
  const render = (row: McpServer | undefined, refreshing: boolean, open = true) => {
    const props = { refresh, close, refreshing, open };
    return act(() =>
      root.render(
        row?.transport.kind === "stdio" ? (
          <AppProgramReview
            {...props}
            service={service}
            program={program}
            account={row.id}
            accounts={localAccounts([row], "here")}
          />
        ) : (
          <AppReview
            {...props}
            target={{ url: web.transport.url }}
            accounts={row ? webAccounts([row], "here") : []}
          />
        ),
      ),
    );
  };
  const button = (label: string) =>
    host.find((el) => el.tagName === "BUTTON" && el.textContent === label)[0]!;
  return { host, render, button, refresh, unmount: () => act(() => root.unmount()) };
}

it("keeps Add guarded and checks a newly saved public result once on request", async () => {
  const { host, render, button, unmount } = mount();
  call
    .mockResolvedValueOnce([])
    .mockResolvedValueOnce(web)
    .mockResolvedValueOnce([web])
    .mockRejectedValueOnce(new Error("Unavailable"));
  try {
    await render(undefined, true);
    expect(button("Add to workspace").attributes.has("disabled")).toBe(true);
    await render(undefined, false);
    await act(() => dispatch(host, button("Add to workspace"), "click", { button: 0 }));
    await render(web, false);
    const check = button("Check tools");
    await render(web, true);
    expect(call.mock.calls.map(([op]) => op)).toEqual(["mcp.list", "mcp.add"]);
    await act(() => dispatch(host, check, "click", { button: 0 }));
    await render(web, false);
    expect(button("Sign in").attributes.has("disabled")).toBe(false);
    expect(call.mock.calls.map(([op]) => op)).toEqual(["mcp.list", "mcp.add", "mcp.list", "mcp.test"]);
  } finally {
    await unmount();
  }
});

it.each([web, local])("keeps the same check button live during a background refresh of $id", async (row) => {
  const { host, render, button, refresh, unmount } = mount();
  const read = Promise.withResolvers<McpServer[]>();
  call.mockReturnValueOnce(read.promise).mockRejectedValueOnce(new Error("Unavailable"));
  try {
    await render(row, false);
    const check = button("Check tools");
    await act(() => dispatch(host, check, "pointerdown", { button: 0 }));
    await render(row, true);
    expect(button("Check tools")).toBe(check);
    expect(check.attributes.has("disabled")).toBe(false);
    expect(button("Remove from workspace").attributes.has("disabled")).toBe(true);
    expect(button("Block all tools").attributes.has("disabled")).toBe(true);
    expect(call).not.toHaveBeenCalled();
    await act(() => dispatch(host, check, "click", { button: 0 }));
    expect(call.mock.calls).toEqual([["mcp.list", {}]]);
    expect(check.attributes.has("disabled")).toBe(true);
    await render({ ...row }, false);
    await act(() => dispatch(host, check, "click", { button: 0 }));
    await act(async () => read.resolve([{ ...row }]));
    expect(host.textContent).toContain("Could not check tools");
    expect(refresh).toHaveBeenCalledTimes(1);
    await render(row, true);
    if (row.transport.kind === "http") expect(button("Sign in").attributes.has("disabled")).toBe(true);
    expect(call.mock.calls).toEqual([
      ["mcp.list", {}],
      ["mcp.test", { id: row.id }],
    ]);
  } finally {
    await unmount();
  }
});

it.each([
  { id: "replacement" },
  { workspace_id: "elsewhere" },
  { removal_review: "changed-without-new-timestamp" },
])("refuses a different account or settings in the independent read %o", async (change) => {
  const { host, render, button, unmount } = mount();
  call.mockResolvedValueOnce([{ ...web, ...change }]);
  try {
    await render(web, true);
    await act(() => dispatch(host, button("Check tools"), "click", { button: 0 }));
    expect(host.textContent).toContain("Could not confirm the same account and settings");
    expect(call.mock.calls).toEqual([["mcp.list", {}]]);
  } finally {
    await unmount();
  }
});

it.each([{ id: "replacement" }, { restricted: true }])(
  "refuses a late matching read after a background update %o",
  async (change) => {
    const { host, render, button, unmount } = mount();
    const read = Promise.withResolvers<McpServer[]>();
    call.mockReturnValueOnce(read.promise);
    try {
      await render(web, true);
      await act(() => dispatch(host, button("Check tools"), "click", { button: 0 }));
      await render({ ...web, ...change }, false);
      await act(async () => read.resolve([web]));
      expect(call.mock.calls).toEqual([["mcp.list", {}]]);
      expect(host.textContent).toContain("Could not confirm the same account and settings");
    } finally {
      await unmount();
    }
  },
);

it("keeps Check again stable and drops the pending check when the review closes", async () => {
  const { host, render, button, unmount } = mount();
  const ready = { ...web, state: "ready" as const };
  const read = Promise.withResolvers<McpServer[]>();
  call.mockReturnValueOnce(read.promise);
  try {
    await render(ready, false);
    const check = button("Check again");
    await render(ready, true);
    expect(button("Check again")).toBe(check);
    await act(() => dispatch(host, check, "click", { button: 0 }));
    await render(ready, false, false);
    await act(async () => read.resolve([ready]));
    expect(call.mock.calls).toEqual([["mcp.list", {}]]);
  } finally {
    await unmount();
  }
});
