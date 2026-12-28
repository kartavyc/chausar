import { act, type ComponentProps, type ReactNode } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { Agent } from "@/contracts";
import { SharedGuidance } from "@/features/agents/guidance";
import { ServerGuidance } from "@/features/agents/server-guidance";
import { serverGuidanceHi } from "@/features/agents/server-guidance-hi";
import { prefs } from "@/kit/prefs";
import { dispatch, Document, type Element } from "./fake-dom";

const fixture = vi.hoisted(() => ({
  owner: true,
  supported: true,
  data: {} as Record<string, unknown>,
  error: null as Error | null,
  read: vi.fn(),
  mutate: vi.fn(),
}));
vi.mock("@/shell/role", () => ({ useOwner: () => fixture.owner }));
vi.mock("@/engine", () => ({
  useHasAll: () => fixture.supported,
  useCurrentServer: () => ({ id: "local" }),
  useWorkspace: () => ({ id: "studio", name: "Studio" }),
  useOp: (op: string, input: unknown, opts: unknown) => {
    fixture.read(op, input, opts);
    return { data: fixture.data[op], error: null };
  },
  useAction: (op: string) => ({
    mutate: (input: unknown) => fixture.mutate(op, input),
    isPending: false,
    error: fixture.error,
  }),
}));
vi.mock("@/kit", async (original) => ({
  ...(await original<typeof import("@/kit")>()),
  Dialog: (p: { title: string; children: ReactNode; actions: ReactNode }) => (
    <section aria-label={p.title}>
      {p.children}
      {p.actions}
    </section>
  ),
  ErrorNote: ({ error }: { error: Error }) => <p>{error.message}</p>,
  Textarea: (props: ComponentProps<"textarea">) => <textarea {...props} />,
}));

const GET = "agents.server_guidance";
const language = prefs.get().language;
let host: Element;
let root: ReturnType<typeof createRoot>;

beforeEach(() => {
  const doc = new Document();
  const view = Object.assign(new EventTarget(), { document: doc, HTMLIFrameElement: class {} });
  doc.defaultView = view;
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  vi.stubGlobal("document", doc);
  vi.stubGlobal("window", view);
  host = doc.createElement("div");
  doc.body.appendChild(host);
  root = createRoot(host as unknown as HTMLElement);
  vi.clearAllMocks();
  fixture.owner = fixture.supported = true;
  fixture.error = null;
  fixture.data = { [GET]: { revision: "r1", shared: { instructions: "Cite sources.", personality: "" } } };
});
afterEach(async () => {
  await act(() => root.unmount());
  vi.unstubAllGlobals();
  prefs.set({ ...prefs.get(), language });
});

const show = (node: ReactNode) => act(() => root.render(node));
const button = (name: string) => host.find((el) => el.tagName === "BUTTON" && el.textContent === name)[0]!;
const click = (name: string) => act(async () => void dispatch(host, button(name), "click", { button: 0 }));
const fields = () =>
  host
    .find((el) => el.tagName === "TEXTAREA")
    .map(
      (el) =>
        Object.entries(el).find(([name]) =>
          name.startsWith("__reactProps"),
        )![1] as ComponentProps<"textarea">,
    );
const edit = (at: number, value: string) =>
  act(() => fields()[at]!.onChange!({ target: { value } } as never));

it("says who receives the text and saves against the version the owner reviewed", async () => {
  await show(<ServerGuidance />);
  expect(fixture.read).toHaveBeenCalledWith(GET, {}, { topics: ["settings"] });
  expect(host.textContent).toContain("Every agent in every workspace on this server receives this text");
  expect(host.textContent).toContain("AI providers");
  expect(host.textContent).toContain("Workspace text is never copied here.");
  expect(host.textContent).toContain("Cite sources.");

  await click("Edit server instructions and style");
  expect(fields().map((f) => f.value)).toEqual(["", "Cite sources."]);
  expect(button("Save for every agent").getAttribute("disabled")).not.toBeNull();
  await edit(1, "Cite two sources. ");
  // Somebody else saves meanwhile. The draft and the version it was based on both stay.
  fixture.data = { [GET]: { revision: "r2", shared: { instructions: "Newer.", personality: "" } } };
  await show(<ServerGuidance />);
  expect(fields()[1]!.value).toBe("Cite two sources. ");
  await click("Save for every agent");
  expect(fixture.mutate).toHaveBeenCalledExactlyOnceWith("agents.set_server_guidance", {
    revision: "r1",
    shared: { instructions: "Cite two sources.", personality: "" },
  });

  fixture.error = new Error("Shared instructions or style changed.");
  await show(<ServerGuidance />);
  expect(host.textContent).toContain("Shared instructions or style changed.");
  expect(fields()[1]!.value).toBe("Cite two sources. ");
});

it("lets the owner withdraw the text and refuses text that is too long", async () => {
  await show(<ServerGuidance />);
  await click("Edit server instructions and style");
  await edit(1, "x".repeat(6001));
  expect(button("Save for every agent").getAttribute("disabled")).not.toBeNull();
  await edit(1, "");
  await click("Save for every agent");
  expect(fixture.mutate).toHaveBeenCalledExactlyOnceWith("agents.set_server_guidance", {
    revision: "r1",
    shared: { instructions: "", personality: "" },
  });
});

it("is absent for members and on engines without it", async () => {
  fixture.owner = false;
  await show(<ServerGuidance />);
  expect(host.textContent).toBe("");
  fixture.owner = true;
  fixture.supported = false;
  await show(<ServerGuidance />);
  expect(host.textContent).toBe("");
  expect(fixture.read).not.toHaveBeenCalled();
});

it("shows an agent’s server text apart from its workspace text", async () => {
  const agent = { id: "editor", workspace_id: "studio", instructions: "" } as Agent;
  const view = {
    workspace_id: "studio",
    shared: { instructions: "", personality: "" },
    inherits_style: false,
    server: { instructions: "Cite sources.", personality: "Be brief." },
    inherits_server_style: true,
  };
  fixture.data = { "agents.guidance": view };
  await show(<SharedGuidance agent={agent} />);
  expect(host.textContent).toContain("Server instructionsCite sources.");
  expect(host.textContent).toContain("Using server styleBe brief.");
  expect(host.textContent).not.toContain("Workspace instructions");
  // The workspace editor starts from the workspace's own words, never the server's.
  await click("Shared instructions and style");
  expect(fields().map((f) => f.value)).toEqual(["", ""]);

  fixture.data = { "agents.guidance": { ...view, inherits_server_style: false } };
  await show(<SharedGuidance agent={agent} />);
  expect(host.textContent).not.toContain("Using server style");
});

it("is in Hindi throughout", async () => {
  prefs.set({ ...prefs.get(), language: "hi" });
  await show(<ServerGuidance />);
  await click(serverGuidanceHi["Edit server instructions and style"]);
  for (const text of [
    serverGuidanceHi["Instructions for every agent on this server"],
    serverGuidanceHi[
      "Leave out anything that belongs to one workspace. Workspace text is never copied here."
    ],
    serverGuidanceHi["Save for every agent"],
  ])
    expect(host.textContent).toContain(text);
  expect(host.textContent).not.toMatch(/Every agent|Server (reply|instructions)|Clear this field/);
});
