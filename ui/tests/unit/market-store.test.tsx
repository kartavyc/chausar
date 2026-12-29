import { getEventListeners } from "node:events";
import { act, StrictMode, type ReactNode } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, expect, it, vi } from "vitest";
import { SkillSets } from "@/features/market/skill-sets";
import type { Listing } from "@/features/market/words";
import { dispatch, Document } from "./fake-dom";

const fixture = vi.hoisted(() => ({ workspace: "one", call: vi.fn() }));
vi.mock("@/engine", async (load) => ({
  ...(await load<typeof import("@/engine")>()),
  useWorkspace: () => ({ id: fixture.workspace }),
  useCurrentServer: () => ({ id: "studio" }),
  useOp: () => ({ data: { role: "owner" } }),
  useHas: () => true,
  useHasAll: () => true,
  useCall: () => fixture.call,
}));
vi.mock("@/shell/role", () => ({
  useOwner: () => true,
  useCan: () => () => true,
  useAgentAccess: () => () => true,
}));
vi.mock("@/features/agents/use-agents", () => ({ useAgents: () => ({ team: [], query: { data: [] } }) }));
vi.mock("@/features/market/examples", () => ({ prompt: () => "" }));
vi.mock("@/kit", async (load) => ({
  ...(await load<typeof import("@/kit")>()),
  Checkbox: () => null,
  Dialog: ({ children, actions }: { children: ReactNode; actions: ReactNode }) => (
    <>
      {children}
      {actions}
    </>
  ),
}));

afterEach(() => vi.unstubAllGlobals());

it("releases selection and recipient stores on closing a skill set or switching workspaces", async () => {
  const doc = new Document();
  const view = Object.assign(new EventTarget(), { document: doc, HTMLIFrameElement: class {} });
  doc.defaultView = view;
  vi.stubGlobal("window", view);
  vi.stubGlobal("document", doc);
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  const getItem = vi.fn((_key: string) => null);
  vi.stubGlobal("localStorage", { getItem });
  const content = "a".repeat(64);
  const items = ["role-fit", "resume-evidence", "interview-practice"].map((id) => ({
    id,
    title: id,
    summary: id,
    kind: "skill",
    version: "1",
    content,
    skill_md: id,
    identity: { kind: "built_in" },
    source: { id: "chausar", kind: "chausar" },
    publisher: { id: "chausar" },
    install_via: "market",
    cost: "Free.",
    blocked: [],
    findings: [],
    values: [],
    needs: [],
    powers: [],
    installed: { installation: id, version: "1", health: { state: "working" } },
  })) as unknown as Listing[];
  fixture.call.mockImplementation(async (op: string, { id }: { id: string }) => {
    if (op === "market.get") return items.find((x) => x.id === id);
    if (op === "market.suggest")
      return { reference: `skill/${id}@chausar~${content}`, version: "1", installed: true };
    return { items: [] };
  });
  const host = doc.createElement("div");
  doc.body.appendChild(host);
  const root = createRoot(host as unknown as HTMLElement);
  const render = async (workspace: string) => {
    fixture.workspace = workspace;
    await act(() =>
      root.render(
        <StrictMode>
          <SkillSets items={items} />
        </StrictMode>,
      ),
    );
  };
  const click = async (label: string) => {
    const button = host.find((e) => e.tagName === "BUTTON" && e.textContent.includes(label))[0]!;
    await act(() => void dispatch(host, button, "click", { button: 0 }));
  };
  const closed = [];
  try {
    await render("one");
    for (let i = 0; i < 6; i++) {
      await click("Job applications");
      expect(host.textContent).toContain("Use together");
      if (!i) {
        await render("two");
        getItem.mockClear();
        for (const name of ["selection", "recipient"]) {
          const key = (ws: string) => `chausar.market.${name}.["studio","${ws}","market-set/role-fit"]`;
          for (const ws of ["one", "two"]) {
            await act(() => void view.dispatchEvent(Object.assign(new Event("storage"), { key: key(ws) })));
          }
          expect.soft(getItem).not.toHaveBeenCalledWith(key("one"));
          expect(getItem).toHaveBeenCalledWith(key("two"));
        }
      }
      await click("Done");
      closed.push(getEventListeners(view, "storage").length);
    }
    expect(closed).toEqual([0, 0, 0, 0, 0, 0]);
  } finally {
    await act(() => root.unmount());
  }
});
