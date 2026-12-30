import { act, type ReactNode } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { Agent, Conversation, Skill } from "@/contracts";
import { SkillTeaching } from "@/features/agents/skill-teaching";
import { hasSkill } from "@/features/agents/skill-access";
import { Document, dispatch, type Element } from "./fake-dom";

const fixture = vi.hoisted(() => ({
  owner: true,
  workspace: "ws",
  session: null as { id: string; proposal_id?: string } | null,
  ask: vi.fn(),
  writes: vi.fn(),
  reads: vi.fn(),
  refetch: vi.fn(),
}));

vi.mock("@/engine", () => ({
  useHasAll: () => true,
  useWorkspace: () => ({ id: fixture.workspace }),
  useOp: (op: string, input: { id: string }) => {
    fixture.reads(op, input);
    return {
      data:
        op === "skills.teaching_session"
          ? fixture.session
          : {
              id: input.id,
              workspace_id: "ws",
              state: "open",
              kind: "work",
              origin: "skill-teaching:agent",
              preview: "Count the samples.",
              active: [],
            },
      refetch: fixture.refetch,
    };
  },
  useAction: (op: string, opts: { onSuccess: (session?: typeof fixture.session) => void }) => ({
    mutate: (input: unknown) => {
      fixture.writes(op, input);
      if (op === "skills.start_teaching") fixture.session = { id: "lesson" };
      if (op === "skills.cancel_teaching") fixture.session = null;
      opts.onSuccess?.(fixture.session);
    },
  }),
}));
vi.mock("@/features/agents/skills", () => ({
  SkillWindow: ({ id }: { id: string | null }) => id && <div>Reviewing {id}</div>,
}));
vi.mock("@/features/agents/use-agents", () => ({}));
vi.mock("@/features/chat/conversation", () => ({
  ConversationView: ({ conversation }: { conversation: Conversation }) => <div>Chat {conversation.id}</div>,
}));
vi.mock("@/shell/role", () => ({ useOwner: () => fixture.owner }));
vi.mock("@/kit", () => ({
  Button: ({ children, onClick }: { children: ReactNode; onClick: () => void }) => (
    <button onClick={onClick}>{children}</button>
  ),
  Dialog: ({ title, children, actions }: { title: string; children: ReactNode; actions: ReactNode }) => (
    <section>
      {title}
      {children}
      {actions}
    </section>
  ),
  Waiting: () => null,
  ErrorNote: () => null,
  confirm: fixture.ask,
}));

const agent = { id: "agent", workspace_id: "ws", name: "Mira", state: "active" } as Agent;
let root: Root;
let host: Element;

const render = () => act(async () => root.render(<SkillTeaching agent={agent} />));
async function click(label: string) {
  const button = host.find((el) => el.tagName === "BUTTON" && el.textContent === label)[0];
  if (!button) throw new Error(label);
  await act(async () => void dispatch(host, button, "click"));
}

beforeEach(() => {
  const document = new Document();
  vi.stubGlobal("document", document);
  vi.stubGlobal("window", Object.assign(new EventTarget(), { document, HTMLIFrameElement: class {} }));
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  host = document.createElement("div");
  document.body.appendChild(host);
  root = createRoot(host as never);
  fixture.owner = true;
  fixture.workspace = "ws";
  fixture.session = null;
  fixture.ask.mockReset();
  fixture.writes.mockReset();
  fixture.reads.mockReset();
});

afterEach(async () => {
  await act(async () => root.unmount());
  vi.unstubAllGlobals();
});

it("starts once, resumes the same chat and opens the existing owner review", async () => {
  await render();
  await click("Learn a skill");
  expect(fixture.writes).toHaveBeenCalledExactlyOnceWith("skills.start_teaching", {
    agent_id: "agent",
    title: "Teach Mira (agent) a skill",
  });
  await click("Ask for a proposal");
  expect(fixture.writes).toHaveBeenLastCalledWith("messages.send", {
    conversation_id: "lesson",
    expected_agents: ["agent"],
    text: "Propose a new skill from the steps and checks we discussed. Ask me first if anything essential is missing.",
  });
  await click("Continue later");
  fixture.session = { id: "lesson", proposal_id: "proposal" };
  await render();
  await click("Resume teaching");
  expect(host.textContent).toContain("Chat lesson");
  await click("Review skill proposal");
  expect(host.textContent).toContain("Reviewing proposal");
  expect(fixture.writes).toHaveBeenCalledTimes(2);
});

it("asks before cancelling and sends only the open session ID", async () => {
  fixture.session = { id: "lesson", proposal_id: "proposal" };
  await render();
  await click("Resume teaching");
  fixture.ask.mockResolvedValueOnce(false).mockResolvedValueOnce(true);
  await click("Cancel lesson");
  expect(fixture.writes).not.toHaveBeenCalled();
  await click("Cancel lesson");
  expect(fixture.writes).toHaveBeenCalledExactlyOnceWith("skills.cancel_teaching", { id: "lesson" });
  expect(host.textContent).not.toContain("Chat lesson");
});

it("hides the lesson without continuing reads when owner or workspace access changes", async () => {
  fixture.session = { id: "lesson" };
  await render();
  await click("Resume teaching");
  fixture.workspace = "other";
  fixture.reads.mockClear();
  await render();
  expect(host.textContent).toBe("");
  expect(fixture.reads).not.toHaveBeenCalled();
  fixture.workspace = "ws";
  fixture.owner = false;
  await render();
  expect(host.textContent).toBe("");
  expect(fixture.reads).not.toHaveBeenCalled();
});

it("requires an explicit selection even after a taught skill is accepted", () => {
  const skill = { id: "skill", origin: "skill-teaching:lesson", state: "active", current: {} } as Skill;
  expect(hasSkill(agent, skill)).toBe(false);
  expect(hasSkill({ ...agent, skills: ["skill"] }, skill)).toBe(true);
});

it("never substitutes a newer chat's proposal for the lesson left open", async () => {
  fixture.session = { id: "first" };
  await render();
  await click("Resume teaching");
  expect(host.textContent).toContain("Chat first");
  fixture.session = { id: "second", proposal_id: "another" };
  await render();
  expect(host.textContent).toContain("This teaching session has ended.");
  expect(host.textContent).not.toContain("Review skill proposal");
  expect(host.textContent).not.toContain("Ask for a proposal");
  expect(host.textContent).not.toContain("Chat second");
  expect(fixture.writes).not.toHaveBeenCalled();
});
