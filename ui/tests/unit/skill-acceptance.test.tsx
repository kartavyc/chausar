import { notifyManager, QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { act, type ReactNode } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { Agent, Skill, SkillVersion } from "@/contracts";
import { SkillProposals, SkillWindow } from "@/features/agents/skills";
import { prefs } from "@/kit/prefs";
import { Document, dispatch, type Element } from "./fake-dom";

const desk = vi.hoisted(() => ({
  owner: true,
  read: vi.fn(),
  write: vi.fn(),
  toast: vi.fn(),
  close: vi.fn(),
  go: vi.fn(),
  request: vi.fn(),
  requested: null as string | null,
}));

// Use real query subscriptions and mutations, without engine event delivery.
vi.mock("@/engine", async (original) => {
  const { useMutation, useQuery } = await import("@tanstack/react-query");
  return {
    ...(await original<typeof import("@/engine")>()),
    useWorkspace: () => ({ id: "studio" }),
    useOperations: () => ({}),
    useHasAll: () => false,
    useStatus: () => ({ state: "online" }),
    useOp: (op: string, input: unknown, options?: { enabled?: boolean; revision?: string }) =>
      useQuery({
        queryKey: [op, "studio", input, options?.revision],
        queryFn: () => desk.read(op, input),
        enabled: options?.enabled,
      }),
    useAction: (op: string, options?: { onSuccess?: (result: unknown) => void }) =>
      useMutation({
        mutationFn: (input: unknown) => desk.write(op, input),
        onSuccess: options?.onSuccess,
      }),
  };
});
vi.mock("@/shell/role", () => ({
  useOwner: () => desk.owner,
  useCan: () => (op: string) => desk.owner && op === "agents.update",
}));
vi.mock("@/shell/router", () => ({
  go: desk.go,
  useQueryValue: () => [desk.requested, desk.request],
}));
vi.mock("@/shell/panel", () => ({ openPanel: vi.fn() }));
vi.mock("@/features/market/local-skills", () => ({ SkillControls: () => null }));
vi.mock("@/features/market/launch-draft", () => ({ Draft: () => null }));
vi.mock("@/kit", async (original) => ({
  ...(await original<typeof import("@/kit")>()),
  Dialog: ({ open, title, children }: { open: boolean; title: string; children: ReactNode }) =>
    open && (
      <div role="dialog">
        {title}
        {children}
      </div>
    ),
  Avatar: () => null,
  Time: () => null,
  toast: desk.toast,
}));

const origin = "playbook:market:skill/evidence-brief:install";
const version = (n: number, by: string, state: SkillVersion["state"]): SkillVersion => ({
  id: "revision-" + n,
  version: n,
  state,
  by,
  description: "Check a claim before pitching it.",
  body: n === 1 ? "Check the primary source." : "Check the primary source and date.",
  why: "",
  runs: [],
  meta: {},
  files: [],
  created_at: n,
});
function proposal(source = origin, by = "owner", update = false): Skill {
  return {
    id: "skl_brief",
    workspace_id: "studio",
    name: "evidence-brief",
    origin: source,
    state: update ? "active" : "draft",
    description: "Evidence brief",
    current: update ? version(1, by, "current") : null,
    proposed: version(update ? 2 : 1, by, "proposed"),
    uses: 0,
    helped: 0,
    created_at: 1,
    updated_at: 2,
  };
}
const initialLanguage = prefs.get().language;
let skill: Skill;
let agent: Agent;
let root: Root;
let host: Element;
let client: QueryClient;

beforeEach(() => {
  vi.clearAllMocks();
  notifyManager.setScheduler(queueMicrotask);
  desk.owner = true;
  desk.requested = null;
  skill = proposal();
  agent = {
    id: "agt_mira",
    name: "Mira",
    workspace_id: "studio",
    state: "active",
    skills: [],
    lead: false,
    hidden: false,
    pinned: false,
    position: 0,
    origin: "owner",
    activity: "idle",
    unread: 0,
    created_at: 1,
    updated_at: 1,
  };
  const ordinary = { ...proposal("owner", "owner", true), id: "skl_notes", proposed: null };
  const other = { ...ordinary, id: "skl_private", origin: "playbook:other" };
  desk.read.mockImplementation((op) => {
    switch (op) {
      case "agents.list":
        return [agent];
      case "skills.list":
        return [ordinary, other, skill];
      case "skills.get":
        return skill;
      case "skills.versions":
        return skill.current ? [skill.current] : [];
      case "people.me":
        return { host_owner: false };
      default:
        throw new Error(op);
    }
  });
  desk.write.mockImplementation(async (op, input) => {
    if (op === "skills.accept") {
      skill = {
        ...skill,
        state: "active",
        proposed: null,
        current: { ...skill.proposed!, state: "current" },
      };
      return skill;
    }
    if (op === "agents.update") {
      agent = { ...agent, skills: input.skills, updated_at: 2 };
      return agent;
    }
    throw new Error(op);
  });
  const doc = new Document();
  vi.stubGlobal("document", doc);
  vi.stubGlobal("window", Object.assign(new EventTarget(), { document: doc, HTMLIFrameElement: class {} }));
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  host = doc.body;
  root = createRoot(host as unknown as HTMLElement);
  client = new QueryClient({ defaultOptions: { queries: { staleTime: Infinity, retry: false } } });
  prefs.set((p) => ({ ...p, language: "en" }));
});

afterEach(async () => {
  await act(async () => root.unmount());
  client.clear();
  notifyManager.setScheduler((callback) => setTimeout(callback, 0));
  prefs.set((p) => ({ ...p, language: initialLanguage }));
  vi.unstubAllGlobals();
});

const button = (label: string) => host.find((el) => el.tagName === "BUTTON" && el.textContent === label)[0];
async function show(view: ReactNode = <SkillProposals />) {
  await act(async () => root.render(<QueryClientProvider client={client}>{view}</QueryClientProvider>));
}
async function click(label: string) {
  const target = button(label);
  if (!target || target.getAttribute("disabled") !== null) throw new Error("Unavailable: " + label);
  await act(async () => void dispatch(host, target, "click"));
}

for (const language of ["en", "hi"] as const) {
  const hi = language === "hi";
  for (const update of [false, true])
    it(`keeps the owner's ${update ? "updated" : "new"} companion open for explicit access in ${language}`, async () => {
      prefs.set((p) => ({ ...p, language }));
      skill = proposal(origin, "owner", update);
      await show();
      const row = update
        ? hi
          ? "आपने संस्करण 2 सुझाया है"
          : "You proposed version 2"
        : hi
          ? "आपने एक नई स्किल सुझाई है"
          : "You proposed a new skill";
      expect(host.textContent).toContain(row);
      await click(hi ? "पढ़ें और तय करें" : "Read and decide");
      expect(host.textContent).toContain(
        update
          ? hi
            ? "आपने संस्करण 1 की जगह संस्करण 2 सुझाया है।"
            : "You proposed version 2 instead of version 1."
          : row + (hi ? "।" : "."),
      );
      expect(host.textContent).toContain(hi ? "मानने के बाद चुनें" : "After accepting, choose");
      await click(hi ? "मानें" : "Accept");
      expect(desk.write).toHaveBeenCalledExactlyOnceWith("skills.accept", {
        id: skill.id,
        version: update ? 2 : 1,
      });
      expect(desk.read.mock.calls.filter(([op]) => op === "skills.get")).toHaveLength(2);
      expect(desk.read.mock.calls.filter(([op]) => op === "skills.list")).toHaveLength(2);
      expect(desk.toast).toHaveBeenCalledWith(
        expect.objectContaining({
          title: hi
            ? "स्वीकार हो गया। जाँचें कि यह कौशल कौन इस्तेमाल कर सकता है।"
            : "Accepted. Review who can use this skill.",
        }),
      );
      expect(host.textContent).not.toContain(row);
      expect(host.textContent).toContain(hi ? "यह स्किल कौन इस्तेमाल कर सकता है?" : "Who can use this skill?");
      expect(host.textContent).toContain(hi ? "नहीं दी गई" : "Not given");
      await click(hi ? "दें" : "Give");
      expect(desk.write).toHaveBeenLastCalledWith("agents.update", {
        id: agent.id,
        skills: ["skl_notes", skill.id],
        expected_skills: [],
      });
      expect(host.textContent).toContain(hi ? "इसके पास है" : "Has it");
    });

  it.each([
    [" skill-teaching:lesson ", []],
    [" playbook:orders ", []],
    ["skill-file", ["@none"]],
    ["agent:agt_mira", ["skl_notes"]],
  ] as const)(
    `keeps access separate for %s when nobody can use it in ${language}`,
    async (source, skills) => {
      prefs.set((p) => ({ ...p, language }));
      skill = proposal(source, "agent:agt_mira");
      agent.skills = [...skills];
      await show(<SkillWindow id={skill.id} onClose={desk.close} />);
      expect(host.textContent).toContain(
        hi ? "Mira (एजेंट) एक नई स्किल सुझा रहा है।" : "Mira (agent) proposes a new skill.",
      );
      await click(hi ? "मानें" : "Accept");
      expect(desk.close).not.toHaveBeenCalled();
      expect(button(hi ? "दें" : "Give")).toBeDefined();
      expect(desk.write).toHaveBeenCalledOnce();
      await click(hi ? "हो गया" : "Done");
      expect(desk.close).toHaveBeenCalledOnce();
    },
  );

  it.each([
    ["agent:agt_mira", []],
    ["skill-file", []],
    ["market:skill/evidence-brief:standalone", []],
    [origin, ["skl_brief"]],
  ] as const)(
    `closes after accepting an available %s revision without changing assignments in ${language}`,
    async (source, skills) => {
      prefs.set((p) => ({ ...p, language }));
      skill = proposal(source, "agent:agt_mira", true);
      agent.skills = [...skills];
      await show();
      expect(host.textContent).toContain(
        hi ? "Mira (एजेंट) संस्करण 2 सुझा रहा है" : "Mira (agent) proposes version 2",
      );
      await click(hi ? "पढ़ें और तय करें" : "Read and decide");
      expect(host.textContent).toContain(
        hi
          ? "Mira (एजेंट) संस्करण 1 की जगह संस्करण 2 सुझा रहा है।"
          : "Mira (agent) proposes version 2 instead of version 1.",
      );
      expect(host.textContent).not.toContain(hi ? "मानने के बाद चुनें" : "After accepting, choose");
      await click(hi ? "मानें" : "Accept");
      expect(desk.toast).toHaveBeenCalledExactlyOnceWith(
        hi
          ? "मान लिया। जिन एजेंटों को यह स्किल मिली है, वे अब इस संस्करण का इस्तेमाल कर सकते हैं।"
          : "Accepted. Agents with access can use this version now.",
      );
      expect(desk.write).toHaveBeenCalledOnce();
      expect(host.textContent).toBe("");
    },
  );
}

it("refreshes the version in use on immediate reopen and rollback without waiting for engine events", async () => {
  skill = proposal("agent:agt_mira", "agent:agt_mira", true);
  const first = skill.current!;
  const baseRead = desk.read.getMockImplementation()!;
  desk.read.mockImplementation((op, input) => {
    if (op !== "skills.versions" || skill.current?.version === 1) return baseRead(op, input);
    return [skill.current, { ...first, state: "previous" }];
  });
  await show();
  await click("Read and decide");
  expect(host.textContent).toContain("Version 1");
  await click("Accept");
  await show(<SkillWindow id={skill.id} onClose={desk.close} />);
  expect(host.textContent).toContain("Its steps, version 2");
  expect(button("Go back to this one")).toBeDefined();
  desk.write.mockImplementationOnce(async () => {
    skill = { ...skill, current: first };
    return skill;
  });
  await click("Go back to this one");
  expect(desk.write).toHaveBeenLastCalledWith("skills.rollback", { id: skill.id, version: 1 });
  expect(host.textContent).toContain("Its steps, version 1");
  expect(button("Go back to this one")).toBeUndefined();
});

it("does not switch to access review when another window accepts the proposal", async () => {
  skill = proposal("agent:agt_mira", "agent:agt_mira", true);
  await show(<SkillWindow id={skill.id} onClose={desk.close} />);
  expect(button("Accept")).toBeDefined();
  skill = { ...skill, proposed: null, current: version(2, "owner", "current") };
  await act(async () => client.invalidateQueries({ queryKey: ["skills.get", "studio", { id: skill.id }] }));
  expect(host.textContent).toContain("Its steps, version 2");
  expect(host.textContent).toContain("Version 2");
  expect(button("Done")).toBeUndefined();
  expect(desk.write).not.toHaveBeenCalled();
});

it("does not present the last cached version as current after the proposal closes", async () => {
  const first = version(1, "owner", "current");
  skill = { ...proposal("owner", "owner", true), proposed: null, current: first };
  const open = () => show(<SkillWindow id={skill.id} onClose={desk.close} />);
  await open();
  expect(host.textContent).toContain("Version 1");
  await show(<div />);
  // The decision refreshed the detail, but closing the window cancelled the
  // matching history read. The original history remains fresh in the cache.
  skill = { ...skill, current: version(2, "owner", "current") };
  await client.invalidateQueries({ queryKey: ["skills.get", "studio", { id: skill.id }] });
  await open();
  expect(host.textContent).toContain("Its steps, version 2");
  expect(host.textContent).toContain("Version 2");
  expect(host.textContent).not.toContain("Version 1");
});

it("reopens the exact accepted skill from the notice after Home removes its last proposal", async () => {
  await show();
  await click("Read and decide");
  await click("Accept");
  await show(null);
  desk.toast.mock.calls[0]![0].action.run();
  expect(desk.go).toHaveBeenCalledWith("/agents/agt_mira?tab=may&reviewSkill=skl_brief");
  desk.requested = skill.id;
  await show(<SkillProposals by={agent.id} />);
  expect(host.textContent).toContain(skill.name);
  expect(button("Give")).toBeDefined();
  expect(desk.write).toHaveBeenCalledOnce();
});

it("attributes an owner's proposal to the owner on a member's device and withholds decisions", async () => {
  desk.owner = false;
  await show();
  expect(host.textContent).toContain("Workspace owner proposes a new skill");
  await click(skill.name);
  expect(host.textContent).toContain("Workspace owner proposes a new skill.");
  expect(button("Accept")).toBeUndefined();
  expect(desk.write).not.toHaveBeenCalled();
});

it("withholds the old proposal and the access controls until the accepted version is read", async () => {
  const refresh = Promise.withResolvers<Skill>();
  await show();
  await click("Read and decide");
  const read = desk.read.getMockImplementation()!;
  desk.read.mockImplementation((op, input) => (op === "skills.get" ? refresh.promise : read(op, input)));
  await click("Accept");
  expect(button("Accept")).toBeUndefined();
  expect(button("Give")).toBeUndefined();
  await act(async () => refresh.resolve(skill));
  expect(button("Give")).toBeDefined();
  expect(desk.write).toHaveBeenCalledOnce();
});

it("keeps the read version pinned when a different proposal arrives before acceptance", async () => {
  await show();
  await click("Read and decide");
  desk.write.mockImplementationOnce(async () => {
    skill = { ...skill, proposed: version(2, "owner", "proposed") };
    throw { code: "conflict" };
  });
  await click("Accept");
  expect(host.textContent).toContain("It changed after you read it.");
  expect(button("Accept")!.getAttribute("disabled")).not.toBeNull();
  expect(desk.toast).not.toHaveBeenCalled();
  await click("I have read version 2");
  await click("Accept");
  expect(desk.write).toHaveBeenLastCalledWith("skills.accept", { id: skill.id, version: 2 });
  expect(button("Give")).toBeDefined();
});

it.each(["other chat", "later version"])("blocks teaching review of a proposal from a %s", async (what) => {
  skill = proposal(what === "other chat" ? "skill-teaching:other" : "skill-teaching:first", "agent:agt_mira");
  if (what === "later version") skill.proposed = version(2, "agent:agt_mira", "proposed");
  await show(<SkillWindow id={skill.id} teachingChat="first" onClose={desk.close} />);
  expect(host.textContent).toContain("This teaching session has ended.");
  expect(host.textContent).not.toContain("Check the primary source");
  expect(button("Accept")).toBeUndefined();
  expect(desk.write).not.toHaveBeenCalled();
});
