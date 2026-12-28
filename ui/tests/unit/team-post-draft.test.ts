import type { Conversation, Message, TeamPost } from "@/contracts";
import { teamDraft, teamPostInput, teamReplyable } from "@/features/chat/team-post-draft";
import { afterEach, expect, it, vi } from "vitest";

const draft: TeamPost = {
  conversation_id: "room",
  text: "",
  request_id: "draft",
  expected_agents: ["guide"],
  expected_access: "review",
};
const file = { id: "file", version: 3, sha256: "a".repeat(64) };
const parent: Message = {
  id: "earlier",
  seq: 1,
  workspace_id: "workspace",
  conversation_id: "room",
  sender: { kind: "owner" },
  state: "complete",
  parts: [{ type: "team_post", text: "Workshop at nine", attachments: [] }],
  pinned: false,
  reactions: [],
  created_at: 1,
  updated_at: 1,
};

afterEach(() => vi.unstubAllGlobals());

it("binds the Team request to the displayed revisions in order, even without text", () => {
  const second = { id: "other", version: 1, sha256: "b".repeat(64) };
  const reply = { ...draft, reply_to: parent.id, expected_reply_updated_at: parent.updated_at };
  const files = [
    { key: "one", name: "plan", pin: file },
    { key: "two", name: "notes", pin: second },
  ];
  const input = teamPostInput(reply, files);
  expect(input).toEqual({
    ...reply,
    files: ["file", "other"],
    expect_files: [
      { ...file, name: "plan" },
      { ...second, name: "notes" },
    ],
  });
  expect(teamPostInput(reply, files)).toEqual(input);
  expect(teamPostInput(reply, [...files, { key: "three", name: "unfinished" }])).toBeUndefined();
  expect(teamPostInput({ ...reply, text: "Team words" }, [])).toEqual({ ...reply, text: "Team words" });
  expect(teamPostInput({ ...draft, reply_to: parent.id }, files)).toBeUndefined();
  expect(teamPostInput({ ...draft, expected_reply_updated_at: 1 }, [])).toEqual(draft);
});

it("restores pinned versions and the reply review in the matching tab draft", () => {
  const saved = new Map<string, string>();
  vi.stubGlobal("sessionStorage", {
    getItem: (key: string) => saved.get(key) ?? null,
    setItem: (key: string, value: string) => saved.set(key, value),
  });
  const chat = { id: "room", kind: "group" } as Conversation;
  const source = teamDraft("team-origin", chat);
  source.set({
    team: true,
    draft: { ...draft, reply_to: parent.id, expected_reply_updated_at: parent.updated_at },
    files: [
      { key: "local", name: "on device", reading: true },
      { key: "stored", name: "workspace", pin: file },
    ],
    busy: "upload",
  });
  const stored = saved.get("chausar.team-post.team-origin")!;
  expect(stored).not.toContain("busy");
  expect(stored).not.toContain("reading");
  saved.set("chausar.team-post.team-restored", stored);
  const restored = teamDraft("team-restored", chat).get();
  expect(restored).toEqual({
    team: true,
    draft: { ...draft, reply_to: parent.id, expected_reply_updated_at: parent.updated_at },
    files: [
      { key: "local", name: "on device" },
      { key: "stored", name: "workspace", pin: file },
    ],
  });
  expect(teamPostInput(restored.draft!, restored.files)).toBeUndefined();
  expect(teamDraft("team-different-writer", chat).get()).toEqual({ team: false, files: [] });
});

it("offers replies to Team posts and completed conversation messages", () => {
  expect(teamReplyable(parent)).toBe(true);
  expect(teamReplyable({ ...parent, parts: [{ type: "text", text: "A reply" }] })).toBe(true);
  expect(teamReplyable({ ...parent, state: "writing" })).toBe(false);
  expect(teamReplyable({ ...parent, sender: { kind: "chausar" } })).toBe(false);
  expect(teamReplyable({ ...parent, parts: [{ type: "text", text: " " }] })).toBe(false);
});
