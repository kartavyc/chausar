import { act, type ReactNode } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { Agent, Skill } from "@/contracts";
import { SkillCopies } from "@/features/agents/skill-folders";
import { Document, dispatch, type Element } from "./fake-dom";

const initial = () => ({
  version_id: "v1",
  text: "Check dates.",
  sha256: "exact",
  review: "shown",
  receipt: null as string | null,
  intact: false,
  enabled: true,
});
const fixture = vi.hoisted(() => ({
  host: true,
  supported: true,
  workspace: "ws",
  copy: {} as ReturnType<typeof initial>,
  writes: vi.fn(),
  reads: vi.fn(),
  reload: vi.fn(),
}));
vi.mock("@/engine", () => ({
  useHasAll: () => fixture.supported,
  useWorkspace: () => ({ id: fixture.workspace }),
  useStatus: () => ({ state: "online" }),
  useOp: (op: string, input: unknown) => {
    if (op === "people.me") return { data: { host_owner: fixture.host } };
    fixture.reads(op, input);
    return { data: fixture.copy, refetch: fixture.reload };
  },
  useAction: (op: string) => ({
    mutate: (input: unknown, opts: { onSettled: () => void }) => {
      fixture.writes(op, input);
      opts.onSettled();
    },
  }),
}));
vi.mock("@/kit", () => ({
  Button: ({ children, onClick }: { children: ReactNode; onClick: () => void }) => (
    <button onClick={onClick}>{children}</button>
  ),
  Dialog: ({ title, children }: { title: string; children: ReactNode }) => (
    <section>
      {title}
      {children}
    </section>
  ),
  ErrorNote: () => null,
  Waiting: () => null,
}));
const agent = { id: "a", workspace_id: "ws", name: "Mira" } as Agent;
const skill = { id: "s", workspace_id: "ws", current: { id: "v1" } } as Skill;
let root: Root;
let host: Element;
const render = () => act(async () => root.render(<SkillCopies agent={agent} skill={skill} />));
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
  Object.assign(fixture, { host: true, supported: true, workspace: "ws", copy: initial() });
  vi.clearAllMocks();
});
afterEach(async () => {
  await act(async () => root.unmount());
  vi.unstubAllGlobals();
});

it("shows the exact steps and binds install, recheck, repair and removal to this agent", async () => {
  await render();
  expect(fixture.reads).not.toHaveBeenCalled();
  await click("Skill copies");
  const target = { agent_id: "a", skill_id: "s" };
  expect(fixture.reads).toHaveBeenCalledWith("skills.folders", target);
  expect(host.textContent).toContain("Check dates.");
  expect(fixture.writes).not.toHaveBeenCalled();
  await click("Install copies");
  expect(fixture.writes).toHaveBeenLastCalledWith("skills.set_folders", {
    target,
    review: "shown",
    install: true,
  });
  Object.assign(fixture.copy, { receipt: "copy1", intact: true, review: "fresh" });
  await render();
  expect(host.textContent).toContain("Both copies match");
  expect(host.textContent).toContain("copy1");
  await click("Check again");
  expect(fixture.reload).toHaveBeenCalledTimes(2);
  Object.assign(fixture.copy, { intact: false, review: "damaged" });
  await render();
  expect(host.textContent).toContain("changed or is missing");
  await click("Repair copies");
  expect(fixture.writes).toHaveBeenLastCalledWith("skills.set_folders", {
    target,
    review: "damaged",
    install: true,
  });
  Object.assign(fixture.copy, { enabled: false, review: "off" });
  await render();
  expect(host.textContent).not.toContain("Repair copies");
  await click("Remove copies");
  expect(fixture.writes).toHaveBeenLastCalledWith("skills.set_folders", {
    target,
    review: "off",
    install: false,
  });
});

it("withholds actions for a different revision, workspace, reader or unsupported host", async () => {
  fixture.copy.version_id = "v2";
  await render();
  await click("Skill copies");
  expect(host.textContent).toContain("This skill changed");
  expect(host.textContent).not.toContain("Install copies");
  fixture.reads.mockClear();
  for (const patch of [
    { workspace: "different" },
    { workspace: "ws", host: false },
    { host: true, supported: false },
  ]) {
    Object.assign(fixture, patch);
    await render();
    expect(host.textContent).toBe("");
  }
  expect(fixture.reads).not.toHaveBeenCalled();
  expect(fixture.writes).not.toHaveBeenCalled();
});

it("allows cleanup while off and never offers to reinstall until the owner turns the skill on", async () => {
  fixture.copy.enabled = false;
  await act(async () => root.render(<SkillCopies agent={agent} skill={{ ...skill, state: "off" }} />));
  await click("Skill copies for Mira (agent)");
  expect(host.textContent).toContain("No copies are saved");
  expect(host.textContent).not.toContain("Install copies");
  fixture.copy.receipt = "saved";
  await act(async () => root.render(<SkillCopies agent={agent} skill={{ ...skill, state: "off" }} />));
  expect(host.textContent).toContain("Saved copies cannot be used");
  expect(host.textContent).not.toContain("Repair copies");
  await click("Remove copies");
  expect(fixture.writes).toHaveBeenCalledExactlyOnceWith("skills.set_folders", {
    target: { agent_id: "a", skill_id: "s" },
    review: "shown",
    install: false,
  });
});
