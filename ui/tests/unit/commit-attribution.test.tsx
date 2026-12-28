import type { ComponentProps } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { Agent, CommitAttribution as Saved, CommitCredit } from "@/contracts";
import { CommitAttribution } from "@/features/agents/commit-attribution";
import { prefs } from "@/kit/prefs";

const fixture = vi.hoisted(() => ({
  owner: true,
  supported: true,
  fetching: false,
  saved: {} as Saved,
  read: vi.fn(),
  mutate: vi.fn(),
  choose: (_value: CommitCredit) => {},
}));

vi.mock("@/shell/role", () => ({ useOwner: () => fixture.owner }));
vi.mock("@/engine", () => ({
  useHasAll: (ops: string[]) => fixture.supported && ops.includes("agents.set_commit_attribution"),
  useWorkspace: () => ({ id: "studio" }),
  useOp: (op: string, input: unknown) => {
    fixture.read(op, input);
    return { data: fixture.saved, isFetching: fixture.fetching };
  },
  useAction: (op: string) => ({ mutate: (input: unknown) => fixture.mutate(op, input) }),
}));
vi.mock("@/kit", async (original) => {
  const kit = await original<typeof import("@/kit")>();
  return {
    ...kit,
    Segmented: (props: ComponentProps<typeof kit.Segmented<CommitCredit>>) => {
      fixture.choose = props.onChange;
      return <kit.Segmented {...props} />;
    },
  };
});

const agent = { id: "editor", workspace_id: "studio", state: "active" } as Agent;
const render = (a?: Agent) => renderToStaticMarkup(<CommitAttribution agent={a} />);
const language = prefs.get().language;
beforeEach(() => {
  vi.clearAllMocks();
  fixture.owner = fixture.supported = true;
  fixture.fetching = false;
  fixture.saved = { default_on: false, choice: "off", agent_id: null };
});
afterEach(() => prefs.set({ ...prefs.get(), language }));

it("shows an owner the server default and submits only the reviewed change", () => {
  const html = render();
  expect(html).toContain('aria-label="Default credit on this server"');
  expect(html).toMatch(/aria-checked="true"[^>]*value="off"/);
  expect(html).not.toContain('value="default"');
  expect(fixture.read).toHaveBeenCalledWith("agents.commit_attribution", {});
  fixture.choose("on");
  expect(fixture.mutate).toHaveBeenCalledExactlyOnceWith("agents.set_commit_attribution", {
    previous: fixture.saved,
    choice: "on",
  });
  prefs.set({ ...prefs.get(), language: "hi" });
  expect(render()).toContain("Git कमिट में चौसर को श्रेय दें");
});

it("distinguishes an explicit exception from following the current server default in both languages", () => {
  fixture.saved = { agent_id: agent.id, default_on: true, choice: "off" };
  expect(render(agent)).toContain("Server default · On");
  expect(fixture.read).toHaveBeenCalledWith("agents.commit_attribution", { agent_id: agent.id });
  prefs.set({ ...prefs.get(), language: "hi" });
  const html = render(agent);
  expect(html).toContain("सर्वर की डिफ़ॉल्ट सेटिंग · चालू");
  expect(html).toMatch(/aria-checked="true"[^>]*value="off"/);
  fixture.choose("default");
  expect(fixture.mutate).toHaveBeenCalledExactlyOnceWith("agents.set_commit_attribution", {
    previous: fixture.saved,
    choice: "default",
  });
  fixture.saved = { ...fixture.saved, choice: "default" };
  fixture.fetching = true;
  expect(render(agent)).toMatch(/aria-checked="true"[^>]*value="default"/);
  fixture.choose("off");
  expect(fixture.mutate).toHaveBeenCalledTimes(1);
});

it("withholds the settings from members, unsupported engines, foreign and archived agents", () => {
  fixture.owner = false;
  expect(render()).toBe("");
  expect(render(agent)).toBe("");
  fixture.owner = true;
  fixture.supported = false;
  expect(render()).toBe("");
  fixture.supported = true;
  expect(render({ ...agent, state: "archived" })).toBe("");
  expect(render({ ...agent, workspace_id: "other" })).toBe("");
  expect(fixture.read).not.toHaveBeenCalled();
});
