import { act, type ComponentProps, type ReactNode } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { Agent } from "@/contracts";
import { EngineError } from "@/engine";
import { Transfer } from "@/features/agents/transfer";
import { prefs } from "@/kit/prefs";
import { dispatch, Document, type Element } from "./fake-dom";

const { call, scope } = vi.hoisted(() => ({ call: vi.fn(), scope: { workspace: "print" } }));
vi.mock("@/engine", async (original) => ({
  ...(await original<typeof import("@/engine")>()),
  useCall: () => call,
  useCurrentServer: () => ({ id: "desktop" }),
  useHas: () => true,
  useWorkspace: () => ({ id: scope.workspace, name: scope.workspace }),
}));
vi.mock("@/kit", async (original) => ({
  ...(await original<typeof import("@/kit")>()),
  Dialog: ({ title, children, actions }: { title: string; children: ReactNode; actions?: ReactNode }) => (
    <div role="dialog" aria-label={title}>
      {children}
      {actions}
    </div>
  ),
}));
vi.mock("@/shell/router", async (original) => ({
  ...(await original<typeof import("@/shell/router")>()),
  go: vi.fn(),
}));

const existing = [{ id: "local", name: "Proof reader", state: "active", hidden: true }] as Agent[];
const sample = {
  format: "grok-bot-export",
  version: 1,
  bots: [
    {
      export_id: "proof",
      name: "Proof reader",
      instructions: "Check trim marks. <img src='https://example.invalid/tracker'>",
      apps: [{ name: "Print calendar", mcp_url: "https://example.invalid/mcp" }],
    },
  ],
  groups: [{ name: "Print shop", members: ["proof", "absent"] }],
};

let root: ReturnType<typeof createRoot>;
let host: Element;
let original: ReturnType<typeof prefs.get>;
beforeEach(() => {
  const doc = new Document();
  doc.defaultView = Object.assign(new EventTarget(), { document: doc, HTMLIFrameElement: class {} });
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  vi.stubGlobal("document", doc);
  vi.stubGlobal("window", doc.defaultView);
  vi.stubGlobal("getComputedStyle", () => ({ lineHeight: "20px" }));
  host = doc.createElement("div");
  doc.body.appendChild(host);
  root = createRoot(host as unknown as HTMLElement);
  original = prefs.get();
  prefs.set({ ...original, language: "en" });
  scope.workspace = "print";
  call.mockReset().mockResolvedValue({ agents: [{ id: "new", name: "Proof reader 2" }], notes: [] });
});
afterEach(async () => {
  await act(() => root.unmount());
  prefs.set(original);
  vi.unstubAllGlobals();
});

const render = () => act(() => root.render(<Transfer team={[]} existing={existing} />));
const button = (label: string) => host.find((el) => el.tagName === "BUTTON" && el.textContent === label)[0]!;
const click = (label: string) => act(async () => void dispatch(host, button(label), "click", { button: 0 }));
const props = <T,>(el: Element) =>
  Object.entries(el).find(([key]) => key.startsWith("__reactProps"))?.[1] as T;
const upload = () =>
  host.find((el) => el.tagName === "INPUT" && props<ComponentProps<"input">>(el).type === "file")[0]!;
const change = (data: unknown) =>
  act(async () => {
    const file = new File([JSON.stringify(data)], "setup.json");
    props<ComponentProps<"input">>(upload()).onChange!({
      target: { files: [file], value: file.name },
    } as never);
  });
const name = () =>
  host.find((el) => el.tagName === "INPUT" && props<ComponentProps<"input">>(el).type !== "file")[0]!;
const edit = (element: Element, value: string) =>
  act(() => props<ComponentProps<"input">>(element).onChange!({ target: { value } } as never));

it("reviews groups, apps and conflicts locally and sends only the confirmed restricted profile", async () => {
  await render();
  await click("Import or export agents");
  await change(sample);
  expect(call).not.toHaveBeenCalled();
  expect(host.textContent).toContain("Name in the export · Proof reader");
  expect(host.textContent).toContain("Print shopProof reader 2");
  expect(host.textContent).toContain("One member is missing from this export.");
  expect(host.textContent).toContain("Apps to set up separatelyPrint calendar");
  expect(host.textContent).not.toContain("Include model, tool and skill settings");
  expect(host.find((el) => el.tagName === "IMG")).toHaveLength(0);

  await edit(name(), "proof reader");
  expect(host.textContent).toContain("This name is already in use.");
  expect(button("Add one agent").getAttribute("disabled")).not.toBeNull();
  await edit(name(), "Proof reader 2");
  const instructions = host.find((el) => el.tagName === "TEXTAREA")[0]!;
  await edit(instructions, "Check trim marks.\npassword: synthetic-password");
  await click("Add one agent");
  expect(host.textContent).toContain("contains a sign-in secret");
  expect(call).not.toHaveBeenCalled();
  await edit(instructions, "Check the print proof.");
  await click("Add one agent");
  expect(call).toHaveBeenCalledExactlyOnceWith("agents.import", {
    bundle: {
      format: "chausar.agents/2",
      skills: [],
      agents: [
        {
          agent: {
            name: "Proof reader 2",
            instructions: "Check the print proof.",
            autonomy: "suggest",
            network: false,
            plan_first: true,
            tools: ["view.show"],
            skills: [],
          },
          skills: ["@none"],
        },
      ],
    },
  });
  expect(host.find((el) => el.getAttribute("aria-label") === "Agents added")).toHaveLength(1);
});

it("drops the review when the workspace changes and blocks a retry after an uncertain write", async () => {
  await render();
  await click("Import or export agents");
  await change(sample);
  scope.workspace = "binding";
  await render();
  expect(host.textContent).not.toContain("Print shop");
  expect(button("Add one agent")).toBeUndefined();
  expect(call).not.toHaveBeenCalled();

  await change(sample);
  call.mockRejectedValueOnce(new EngineError({ code: "uncertain", message: "Connection lost" }));
  await click("Add one agent");
  expect(host.textContent).toContain("Check the workspace for the agents before trying again.");
  expect(button("Add one agent")).toBeUndefined();
  expect(button("Done")).toBeDefined();
  expect(call).toHaveBeenCalledTimes(1);
});

it("shows the group and app requirements in Hindi", async () => {
  prefs.set({ ...original, language: "hi" });
  await render();
  await click("एजेंट आयात या निर्यात करें");
  await change(sample);
  expect(host.textContent).toContain("निर्यात में शामिल समूह");
  expect(host.textContent).toContain("अलग से सेट अप किए जाने वाले ऐप");
  expect(call).not.toHaveBeenCalled();
});
