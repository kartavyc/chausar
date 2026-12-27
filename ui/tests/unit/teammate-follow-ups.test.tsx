import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, expect, it, vi } from "vitest";
import { type Output } from "@/engine";
import { TeammateFollowUps } from "@/features/home/teammate-follow-ups";
import { prefs } from "@/kit/prefs";

const hooks = vi.hoisted(() => ({ list: vi.fn(), mutate: vi.fn() }));
vi.mock("@/engine", async (original) => ({
  ...(await original<typeof import("@/engine")>()),
  useWorkspace: () => ({ id: "ws_test", name: "Paper studio" }),
  useOp: (op: string) => (op === "tasks.chat_follow_ups" ? hooks.list() : { data: [] }),
  useAction: () => ({ mutate: hooks.mutate }),
}));

const original = prefs.get();
afterEach(() => prefs.set(original));

const proposal = {
  id: "tsk_first",
  conversation_id: "cnv_main",
  request_id: "msg_original",
  agent_id: "agt_worker",
  title: "Falcon report",
  state: "review",
  task_state: "working",
} satisfies Output<"tasks.chat_follow_ups">["items"][number];

function render(items: Output<"tasks.chat_follow_ups">["items"]) {
  hooks.list.mockReturnValue({ data: { items, more: false } });
  return renderToStaticMarkup(<TeammateFollowUps close={vi.fn()} />);
}

it("shows an early post as ready to review and keeps a different task open", () => {
  const other = { ...proposal, id: "tsk_other", request_id: "msg_other", state: "open" } as const;
  const early = render([{ ...proposal, task_state: "done" }, other]);
  expect(early).toContain("Track follow-up");
  expect(early).toContain("Ready to review");
  expect(early).toContain("Waiting for the teammate’s result");
  expect(early).not.toContain("Open posted result");
  const reviewed = render([
    { ...proposal, state: "completed", task_state: "done", post_id: "msg_post" },
    other,
  ]);
  expect(reviewed).toContain("Result posted");
  expect(reviewed).toContain('href="/chat/cnv_main?message=msg_post"');
  expect(reviewed).toContain('href="/chat/cnv_main?message=msg_original"');
  expect(reviewed).toContain('href="/chat/cnv_main?message=msg_other"');
  expect(reviewed).toContain("Waiting for the teammate’s result");
  expect(reviewed).not.toContain("Track follow-up");
  expect(hooks.mutate).not.toHaveBeenCalled();
});

it("localizes completion without changing the exact chat target", () => {
  prefs.set({ ...original, language: "hi" });
  const html = render([{ ...proposal, state: "completed", task_state: "done", post_id: "msg_post" }]);
  expect(html).toContain("नतीजा चैट में आ गया");
  expect(html).toContain("चैट में नतीजा खोलें");
  expect(html).toContain('href="/chat/cnv_main?message=msg_post"');
});
