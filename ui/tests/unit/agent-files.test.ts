import { expect, it } from "vitest";
import type { Agent, Conversation, Entry, LinkedFolder, Terminal } from "@/contracts";
import {
  agentRoot,
  agentSession,
  childOf,
  directAgent,
  sessionTitle,
  sharedFolders,
} from "@/features/files/agent-scope";

const dir = "Agents/Ira";
const agent = {
  id: "ira",
  dir,
  workspace_id: "kites",
  state: "active",
  hidden: false,
  extra_dirs: ["/project/team"],
} as Agent;
const chat = {
  id: "summer",
  kind: "direct",
  state: "open",
  agent_ids: ["ira"],
  workspace_id: "kites",
} as Conversation;

it("binds the saved folder and direct conversation to this workspace and visible agent", () => {
  expect(agentRoot(agent, "ira", "kites")).toBe(dir);
  expect(agentRoot(agent, "ira", "other")).toBeUndefined();
  expect(agentRoot(agent, "riya", "kites")).toBeUndefined();
  for (const value of ["", "Agents", "Agents/..", "Agents/Ira/Else", "Agents/Ira\\Else", "Linked/Ira"])
    expect(agentRoot({ ...agent, dir: value }, "ira", "kites")).toBeUndefined();
  expect(agentRoot({ ...agent, state: "archived" }, "ira", "kites")).toBeUndefined();
  expect(agentRoot({ ...agent, hidden: true }, "ira", "kites")).toBeUndefined();
  expect(directAgent(chat, "summer", "kites")).toBe("ira");
  expect(directAgent(chat, "summer", "next")).toBeUndefined();
  expect(directAgent(chat, "winter", "kites")).toBeUndefined();
  expect(directAgent({ ...chat, kind: "group" }, "summer", "kites")).toBeUndefined();
  expect(directAgent({ ...chat, agent_ids: ["ira", "riya"] }, "summer", "kites")).toBeUndefined();
});

it("requires an exact grant, unique linked name and direct child in the same workspace", () => {
  const link: LinkedFolder = {
    name: "Team",
    path: "Linked/Team",
    disk_path: "/project/team",
    created_at: 100,
  };
  const unlisted = { ...link, name: "team", path: "Linked/team", disk_path: "/project/team-old" };
  expect(sharedFolders(agent, [link])).toEqual([link]);
  expect(sharedFolders(agent, [unlisted])).toEqual([]);
  expect(sharedFolders(agent, [link, unlisted])).toEqual([]);
  expect(sharedFolders({ ...agent, extra_dirs: [] }, [link])).toEqual([]);
  const file = { workspace_id: "kites", state: "live", path: dir + "/post.txt" };
  const row = { kind: "file", name: "post.txt", path: file.path, file } as Entry;
  expect(childOf(row, dir, "kites")).toBe(true);
  expect(childOf(row, dir, "other")).toBe(false);
  expect(childOf({ ...row, path: "Agents/Ira Patel/post.txt" }, dir, "kites")).toBe(false);
  expect(childOf({ ...row, kind: "folder", name: "..", path: dir + "/.." }, dir, "kites")).toBe(false);
});

it("never reuses a shell for a different agent, even if its folder was reused", () => {
  const shell = { kind: "shell", by: "owner", cwd: dir, title: sessionTitle(dir, "ira") } as Terminal;
  expect(agentSession(shell, dir, "ira")).toBe(true);
  expect(agentSession(shell, dir, "riya")).toBe(false);
  expect(agentSession({ ...shell, by: "agent:ira" }, dir, "ira")).toBe(false);
  expect(agentSession({ ...shell, cwd: dir + " Patel" }, dir, "ira")).toBe(false);
  expect(agentSession({ ...shell, kind: "process" }, dir, "ira")).toBe(false);
});
