import { it, expect } from "vitest";
import { destination } from "@/features/home/notice-destination";

it("opens exactly the verified approval, website panel or chat", () => {
  const approval = { kind: "needs_you", key: "approval:ap_1", path: "/approvals/ap_1" };
  expect(destination(approval)).toBe("/approvals?panel=approval:ap_1");
  expect(destination({ ...approval, key: "approval:ap_2" })).toBeUndefined();
  expect(destination({ kind: "enquiries", key: "site", path: "/?enquiries=site_2" })).toBe(
    "/?panel=enquiries:site_2",
  );
  expect(destination({ kind: "agent_help", key: "agent_help", path: "/chat/room_1" })).toBe("/chat/room_1");
  expect(destination({ kind: "agent_help", key: "agent_help", path: "/work" })).toBe(
    "/work?focus=needs_help",
  );
  for (const path of [
    "//other.test",
    "/chat//other.test",
    "/chat/chat_1?panel=approval:ap_2",
    "/chat/..",
    "/chat/room%2f2",
    "/settings/devices",
    "javascript:void(0)",
  ]) {
    expect(destination({ kind: "agent_done", key: "agent_done", path })).toBeUndefined();
  }
});

it("opens the current AI account in Settings from a desktop sign-in notice", () => {
  const signIn = {
    kind: "ai_sign_in",
    key: "ai-sign-in:provider_17",
    path: "/settings/ai?provider=provider_17",
  };
  expect(destination(signIn)).toBe(signIn.path);
  for (const path of [
    "/",
    "/settings/ai?provider=provider_18",
    "/settings/ai?provider=provider_17&provider=provider_18",
    "/settings/ai?provider=%70rovider_17",
    "//example.test/settings/ai?provider=provider_17",
    "/settings/devices?provider=provider_17",
  ]) {
    expect(destination({ ...signIn, path })).toBeUndefined();
  }
});

it("opens only the occurrence named by a routine failure notice", () => {
  const failure = {
    kind: "routine_failed",
    key: "routine-failure:wfr_17",
    path: "/workflows/runs/wfr_17",
  };
  expect(destination(failure)).toBe(failure.path);
  for (const path of ["/", "/workflows/runs/wfr_18", "/workflows/runs/wfr_17?open=more", "//other.test"]) {
    expect(destination({ ...failure, path })).toBeUndefined();
  }
});
