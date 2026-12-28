import { renderToStaticMarkup } from "react-dom/server";
import { Tooltip } from "radix-ui";
import { expect, it, vi } from "vitest";
import { prefs } from "@/kit/prefs";
import { WindowSharing } from "@/features/computer/view";

const state = vi.hoisted(() => ({
  available: false,
  task: false,
  problem: "",
  reason: "",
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
      last_view_end: state.reason,
      window_problem: state.problem,
      team_view_available: state.task,
      live_view_available: state.available,
      view: state.stage
        ? {
            id: "view_one",
            team: state.task
              ? {
                  task: { agent_id: "agent_mira", purpose: "Example\u202e total", seconds: 60 },
                  name: "Mira",
                  revision: "first",
                }
              : null,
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
vi.mock("@/features/agents/use-agents", async (original) => ({
  ...(await original<typeof import("@/features/agents/use-agents")>()),
  useAgents: () => ({ team: [{ id: "agent_mira", name: "Mira", state: "active" }], query: {} }),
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

it("names the team task and deadline on the host without silently capturing or granting a second look", () => {
  state.task = true;
  try {
    const request = render("viewer", "");
    expect(request).toContain("Time from request");
    expect(request).toContain("Reason shown to the host");
    expect(request).toContain("Request one window picture");
    const host = render("host", "waiting");
    expect(host).toContain("Mira");
    expect(host).toContain("agent_mira");
    expect(host).toContain("Example total");
    expect(host).not.toContain("\u202e");
    expect(host).toContain("60 seconds after the request");
    expect(host).toContain("Decline");
    expect(host).toContain("agent gets no picture or control");
    expect(render("host", "ready")).toContain("Stop sharing");
    expect(render("viewer", "viewed")).not.toContain("Request another picture");
    expect(render("viewer", "ready", 0)).not.toContain("View picture");
    prefs.set({ ...prefs.get(), language: "hi" });
    const hi = render("host", "waiting");
    expect(hi).toContain("टीम का एजेंट");
    expect(hi).toContain("60 सेकंड");
    expect(hi).toContain("एजेंट को तस्वीर या नियंत्रण नहीं मिलेगा");
  } finally {
    state.task = false;
    prefs.set({ ...prefs.get(), language: "en" });
  }
});

it("explains host permission problems and a missed decline in Hindi", () => {
  state.reason = "denied";
  state.problem = "This host cannot share window pictures on Windows or Linux.";
  try {
    prefs.set({ ...prefs.get(), language: "hi" });
    const html = render("viewer", "");
    expect(html).toContain("विंडो देखने का अनुरोध अस्वीकार हुआ");
    expect(html).toContain("तस्वीरें साझा नहीं कर सकता");
    expect(html).toContain("सर्वर से जुड़ने पर उसके डेस्कटॉप का इस्तेमाल होता है");
    prefs.set({ ...prefs.get(), language: "en" });
    expect(render("viewer", "")).toContain("A server connection uses the server’s desktop");
    expect(render("host", "")).not.toContain("A server connection uses the server’s desktop");
    expect(html).toContain("disabled");
    expect(state.windows).not.toHaveBeenCalled();
  } finally {
    state.problem = "";
    state.reason = "";
    prefs.set({ ...prefs.get(), language: "en" });
  }
});

it("routes an unavailable remote connection to Computer control without displaying its address", () => {
  const original = prefs.get();
  try {
    prefs.set({ ...original, language: "en" });
    const remote = render("unavailable", "");
    expect(remote).toContain("go to Settings, then Computer control");
    expect(remote).toContain("A server connection uses the server’s desktop");
    expect(remote).not.toContain("studio.example.test");
    expect(remote).not.toContain("Open settings");
    expect(state.windows).not.toHaveBeenCalled();
    prefs.set({ ...original, language: "hi" });
    expect(render("unavailable", "")).toContain("सेटिंग में कंप्यूटर नियंत्रण चुनें");
  } finally {
    prefs.set(original);
  }
});
