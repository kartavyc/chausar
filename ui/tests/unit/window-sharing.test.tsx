import { renderToStaticMarkup } from "react-dom/server";
import { Tooltip } from "radix-ui";
import { expect, it, vi } from "vitest";
import { WindowSharing } from "@/features/computer/view";

const state = vi.hoisted(() => ({
  available: false,
  role: "host",
  stage: "waiting",
  connection: "online",
  remaining: 30_000,
  workspace: "studio",
  call: vi.fn(),
  windows: vi.fn(() => ({ data: [] })),
}));

vi.mock("@/features/computer/session", () => ({
  useComputerSessions: () => ({
    dataUpdatedAt: Date.now(),
    data: {
      view_role: state.role,
      live_view_available: state.available,
      view: state.stage
        ? {
            id: "view_one",
            turn: 1,
            state: state.stage,
            workspace_id: "studio",
            workspace: "Studio",
            remaining_ms: state.remaining,
            device_name: "Noor\u202e",
            device_id: "dev_noor",
          }
        : null,
    },
  }),
}));
vi.mock("@/features/computer/access", () => ({ useOpenApps: () => ({ data: [] }) }));
vi.mock("@/engine", async (original) => ({
  ...(await original<typeof import("@/engine")>()),
  useCurrentServer: () => ({ id: "host", url: "https://studio.example.test" }),
  useWorkspace: () => ({ id: state.workspace, name: "Studio" }),
  useEngine: () => ({}),
  useStatus: () => ({ state: state.connection }),
  useChosenWorkspace: () => [],
  useOp: state.windows,
  useCall: () => state.call,
  useAction: () => ({ mutate: state.call }),
}));

function render(
  role: string,
  stage: string,
  remaining = 30_000,
  workspace = "studio",
  connection = "online",
) {
  Object.assign(state, { role, stage, remaining, workspace, connection });
  vi.clearAllMocks();
  const html = renderToStaticMarkup(
    <Tooltip.Provider>
      <WindowSharing />
    </Tooltip.Provider>,
  );
  expect(state.call).not.toHaveBeenCalled();
  expect(html).not.toContain("<img");
  return html;
}

it("shows the host the device and a decline action before any picture can be shared", () => {
  expect(render("host", "")).toContain("full owner access");
  const host = render("host", "waiting");
  expect(host).toContain("dev_noor");
  expect(host).toContain("Decline");
  expect(host).not.toContain("\u202e");
  expect(host).not.toContain("Share this picture once");
  expect(state.windows).toHaveBeenCalledWith("computer.windows", {}, expect.anything());
  expect(render("host", "waiting", 30_000, "elsewhere")).toContain("Manage in Studio");
  expect(state.windows).not.toHaveBeenCalled();
  expect(render("host", "ready")).toContain("Stop sharing");
});

it("never lists windows for the viewer and offers only the action appropriate to this turn", () => {
  expect(render("viewer", "")).toContain("Request a picture");
  expect(render("viewer", "waiting")).toContain("Cancel request");
  expect(state.windows).not.toHaveBeenCalled();
  expect(render("viewer", "ready")).toContain("View picture");
  expect(render("viewer", "viewed")).toContain("Request another picture");
  expect(render("viewer", "ready", 0)).not.toContain("View picture");
  expect(render("viewer", "ready", 30_000, "studio", "connecting")).not.toContain("View picture");
  expect(render("unavailable", "")).not.toContain("Request a picture");
});

it("keeps live requests separate and never approves, resumes or captures on mount", () => {
  const unavailable = render("viewer", "");
  expect(unavailable).toContain("Each picture needs approval");
  expect(unavailable).not.toContain("Request a 15-second live view");
  state.available = true;
  try {
    const choices = render("viewer", "");
    expect(choices.indexOf("Request a picture")).toBeLessThan(
      choices.indexOf("Request a 15-second live view"),
    );
    const pending = render("host", "live_waiting");
    expect(pending).toContain("Live view request");
    expect(pending).toContain("dev_noor");
    expect(pending).toContain("Decline");
    expect(pending).not.toContain("Share live for 15 seconds");
    expect(pending).not.toContain("Share this picture once");
    const active = render("host", "live", 9000);
    expect(active).toContain("Live view on");
    expect(active).toContain("Stop sharing");
    expect(active).toContain("cannot resume");
    expect(render("viewer", "live", 9000)).toContain("Watch live");
    expect(state.windows).not.toHaveBeenCalled();
    expect(render("viewer", "live", 0)).not.toContain("Watch live");
  } finally {
    state.available = false;
  }
});
