import { renderToStaticMarkup } from "react-dom/server";
import { expect, it, vi } from "vitest";
import { WindowHandoff, type Handoff } from "@/features/computer/handoff";

const state = vi.hoisted(() => ({
  host: true,
  handoff: undefined as Handoff | undefined,
  call: vi.fn(),
}));

vi.mock("@/features/computer/session", () => ({
  useComputerSessions: () => ({
    data: { view_role: state.host ? "host" : "viewer", handoff: state.handoff },
    refetch: vi.fn(),
  }),
}));
vi.mock("@/features/computer/access", () => ({
  useOpenApps: () => ({
    data: [{ pid: 11, name: "Fixture app", allowed: true }],
    refetch: vi.fn(),
  }),
}));
vi.mock("@/engine", async (original) => ({
  ...(await original<typeof import("@/engine")>()),
  useAction: () => ({ mutate: state.call }),
  useCall: () => state.call,
  useChosenWorkspace: () => ["private", vi.fn()],
  useCurrentServer: () => ({ id: "engine" }),
  useOp: () => ({ data: [{ pid: 11, id: 1, title: "Fixture window" }], refetch: vi.fn() }),
  useStatus: () => ({ state: "online" }),
  useWorkspace: () => ({ id: "private" }),
}));

const waiting = {
  id: "handoff_test",
  workspace_id: "private",
  device_id: "device_noor",
  device_name: "Noor\u202e",
  active: false,
  remaining_ms: 25_000,
  pid: 11,
  window: null,
  next: null,
};

function render(host: boolean, handoff: Handoff) {
  Object.assign(state, { host, handoff });
  vi.clearAllMocks();
  const html = renderToStaticMarkup(<WindowHandoff />);
  expect(state.call).not.toHaveBeenCalled();
  expect(html).not.toContain("<img");
  return html;
}

it("asks the host to review one window and shows which device requested it", () => {
  const html = render(true, { available: true, can_request: false, request: waiting });
  expect(html).toContain("device_noor");
  expect(html).toContain("Noor");
  expect(html).not.toContain("\u202e");
  expect(html).toContain("Review window");
  expect(html).not.toContain("Allow window control");
  expect(html).toContain("Decline");
});

it("shows Stop and deliberate hand back while the host supervises", () => {
  const html = render(true, {
    available: true,
    can_request: false,
    request: { ...waiting, active: true, remaining_ms: 9_000, window: "Fixture window #1" },
  });
  expect(html).toContain("Window control is active");
  expect(html).toContain("Fixture window #1");
  expect(html).toContain("Stop now");
  expect(html).toContain("Choose Hand back");
  expect(html).toContain("Expires in 9 seconds");
});

it("keeps a remounted paired client from sending input or seeing a window title", () => {
  const html = render(false, {
    available: true,
    can_request: false,
    request: { ...waiting, pid: null, active: true, next: 1 },
  });
  expect(html).toMatch(/<button[^>]+disabled=""[^>]*>Scroll up<\/button>/);
  expect(html).toMatch(/<button[^>]+disabled=""[^>]*>Scroll down<\/button>/);
  expect(html).not.toContain("Fixture window");
  expect(html).toContain("Give up control");
  expect(render(false, { available: false, can_request: false, request: null })).toBe("");
});
