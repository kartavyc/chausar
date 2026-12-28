import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, expect, it, vi } from "vitest";
import type { Conversation } from "@/contracts";
import { MemberMemory } from "@/features/chat/channel-memory";
import { prefs } from "@/kit/prefs";

const { role, chatAccess, supported } = vi.hoisted(() => ({
  role: vi.fn(() => "member"),
  chatAccess: vi.fn(() => true),
  supported: vi.fn(() => true),
}));

vi.mock("@/engine", async (load) => ({
  ...(await load<typeof import("@/engine")>()),
  useWorkspace: () => ({ id: "ws_synthetic" }),
  useHasAll: supported,
}));
vi.mock("@/shell/role", async (load) => ({
  ...(await load<typeof import("@/shell/role")>()),
  useCan: () => () => true,
  useRole: role,
  useConversationAccess: () => chatAccess,
}));

const before = prefs.get();
afterEach(() => {
  prefs.set(before);
  vi.resetAllMocks();
});

function render(overrides: Partial<Conversation> = {}) {
  const chat = {
    id: "cnv_local",
    workspace_id: "ws_synthetic",
    state: "open",
    kind: "direct",
    origin: "model-client:member:synthetic",
    ...overrides,
  } as Conversation;
  return renderToStaticMarkup(<MemberMemory chat={chat} />);
}

it("labels private memories only in the member's own desktop chat", () => {
  prefs.set({ ...before, language: "en" });
  expect(render()).toContain("Private chat memories");
  prefs.set({ ...before, language: "hi" });
  expect(render()).toContain("निजी चैट की यादें");
  for (const origin of [
    "person:fictional",
    "model-client:external",
    "model-client:side:example",
    "model-client:example:mcp",
    "model-client:retired",
  ]) {
    expect(render({ origin })).toBe("");
  }
  expect(render({ kind: "group" })).toBe("");
  expect(render({ workspace_id: "other" })).toBe("");
  expect(render({ state: "paused" })).toBe("");
});

it("hides the editor on role, access and engine capability changes", () => {
  for (const other of ["viewer", "owner"]) {
    role.mockReturnValueOnce(other);
    expect(render()).toBe("");
  }
  chatAccess.mockReturnValueOnce(false);
  expect(render()).toBe("");
  supported.mockReturnValueOnce(false);
  expect(render()).toBe("");
});
