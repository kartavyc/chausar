import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, expect, it, vi } from "vitest";
import type { ThreadView } from "@/contracts";
import { TeamsReply } from "@/features/inbox/teams-reply";
import { prefs } from "@/kit/prefs";

const state = vi.hoisted(() => ({ owner: true, supported: true, call: vi.fn() }));
vi.mock("@/engine", async (original) => ({
  ...(await original<typeof import("@/engine")>()),
  useCall: () => state.call,
  useStatus: () => ({ state: "online" }),
  useHasAll: () => state.supported,
}));
vi.mock("@/shell/role", () => ({ useOwner: () => state.owner }));

const original = prefs.get();
afterEach(() => {
  prefs.set(original);
  state.owner = true;
  state.supported = true;
  state.call.mockClear();
});

function reply(block?: ThreadView["draft_block"]) {
  const view = {
    thread: { id: "thread-fixture" },
    reply_revision: "latest",
    reply_to: "peer-fixture",
    draft_block: block,
  } as ThreadView;
  return renderToStaticMarkup(<TeamsReply view={view} refresh={vi.fn()} />);
}

it("asks the owner to review in both languages before the send action is available", () => {
  const en = reply();
  expect(en).toContain("Review Teams reply");
  expect(en).not.toContain("Send this Teams reply");
  prefs.set({ ...original, language: "hi" });
  expect(reply()).toContain("Teams का जवाब जाँचें");
  expect(state.call).not.toHaveBeenCalled();
});

it("holds the editor on a stale account, a pending delivery and engines without Teams operations", () => {
  expect(reply("account")).toContain("Check Teams inbox sync in Connections");
  expect(reply("delivery_pending")).toBe("");
  state.owner = false;
  expect(reply()).toBe("");
  state.owner = true;
  state.supported = false;
  expect(reply()).toBe("");
});
