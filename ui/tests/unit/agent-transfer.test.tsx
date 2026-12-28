import { act, type ComponentProps, type ReactNode } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { Agent } from "@/contracts";
import { EngineError } from "@/engine";
import { Transfer } from "@/features/agents/transfer";
import { prefs } from "@/kit/prefs";
import { go } from "@/shell/router";
import { archive } from "../agent-zip";
import { dispatch, Document, type Element } from "./fake-dom";

const { call, scope } = vi.hoisted(() => ({
  call: vi.fn(),
  scope: { workspace: "print", owner: false, serverTransfer: true },
}));
vi.mock("@/engine", async (original) => ({
  ...(await original<typeof import("@/engine")>()),
  useCall: () => call,
  useCurrentServer: () => ({ id: "desktop" }),
  useHas: () => true,
  useHasAll: () => scope.serverTransfer,
  useWorkspace: () => ({ id: scope.workspace, name: scope.workspace }),
}));
vi.mock("@/shell/role", () => ({ useOwner: () => scope.owner }));
vi.mock("@/kit", async (original) => ({
  ...(await original<typeof import("@/kit")>()),
  Checkbox: ({ label, checked, disabled, onChange }: ComponentProps<typeof import("@/kit").Checkbox>) => (
    <button disabled={disabled} onClick={() => onChange(!checked)}>
      {label}
    </button>
  ),
  Select: ({
    onChange,
    options,
  }: {
    onChange: (id: string) => void;
    options: { value: string; label: string }[];
  }) => <button onClick={() => onChange(options[0]!.value)}>{options[0]!.label}</button>,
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
  scope.owner = false;
  scope.serverTransfer = true;
  call.mockReset().mockResolvedValue({ agents: [{ id: "new", name: "Proof reader 2" }], notes: [] });
});
afterEach(async () => {
  await act(() => root.unmount());
  prefs.set(original);
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

const render = () => act(() => root.render(<Transfer team={[]} existing={existing} />));
const button = (label: string) => host.find((el) => el.tagName === "BUTTON" && el.textContent === label)[0]!;
const click = (label: string) => act(async () => void dispatch(host, button(label), "click", { button: 0 }));

it("opens the current server’s ZIP transfer only for an owner with support", async () => {
  const label = "Transfer agents between servers";
  await render();
  await click("Import or export agents");
  expect(button(label)).toBeUndefined();
  scope.owner = true;
  scope.serverTransfer = false;
  await render();
  expect(button(label)).toBeUndefined();
  scope.serverTransfer = true;
  await render();
  await click(label);
  expect(go).toHaveBeenCalledWith("/settings/data?show=instance-transfer");
  expect(call).not.toHaveBeenCalled();
});
const props = <T,>(el: Element) =>
  Object.entries(el).find(([key]) => key.startsWith("__reactProps"))?.[1] as T;
const upload = () =>
  host.find((el) => el.tagName === "INPUT" && props<ComponentProps<"input">>(el).type === "file")[0]!;
const change = (data: unknown) =>
  act(async () => {
    const file = data instanceof File ? data : new File([JSON.stringify(data)], "setup.json");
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

const portable = {
  format: "chausar.agents/3",
  agents: [
    {
      agent: {
        name: "Proof reader",
        description: "Original description",
        instructions: "Check trim marks.",
        personality: "Private personality",
        role: "Private role",
        provider_id: "private-account",
        wait_for_ai: true,
        fallbacks: [{ provider_id: "backup-account" }],
        model: "private-model",
        tools: ["*"],
        network: true,
        autonomy: "full",
        browser_profile: "private-browser",
        folder: "private-folder",
        history: ["private-history"],
      },
      skills: ["private-skill"],
    },
  ],
  skills: [{ name: "private-skill", body: "private-body" }],
};
const renderExport = () =>
  act(() => root.render(<Transfer team={[{ ...existing[0]!, hidden: false }]} existing={existing} />));

it("downloads only the edited Rakazo setup and reviews the same JSON as a restricted draft", async () => {
  const create = vi.spyOn(URL, "createObjectURL").mockReturnValue("blob:setup");
  const save = vi.fn();
  const doc = host.ownerDocument;
  const element = doc.createElement.bind(doc);
  doc.createElement = (tag) => Object.assign(element(tag), tag === "a" ? { click: save } : {});
  Object.assign(window, { setTimeout: vi.fn() });
  call.mockResolvedValueOnce(portable).mockResolvedValueOnce(portable);
  await renderExport();
  await click("Import or export agents");
  expect(button("Review Rakazo setup").getAttribute("disabled")).not.toBeNull();
  await click("Proof reader");
  await click("Review Rakazo setup");
  expect(call).toHaveBeenCalledExactlyOnceWith("agents.export", { ids: ["local"] });
  expect(host.textContent).toContain("Remove personal details");
  expect(host.textContent).not.toMatch(/Include model|Private role|Private personality|switch accounts/);
  const [description, instructions] = host.find((el) => el.tagName === "TEXTAREA");
  expect(props<ComponentProps<"textarea">>(description!).value).toBe("Original description");
  await edit(name(), "Paper guide");
  await edit(description!, "Write to example@example.invalid");
  await click("Download Rakazo setup");
  expect(host.textContent).toContain("Remove contact details");
  expect(create).not.toHaveBeenCalled();
  await edit(description!, "Checks paper.");
  await edit(instructions!, "Check the paper size.");
  await click("Download Rakazo setup");
  expect(call).toHaveBeenNthCalledWith(2, "agents.export", { ids: ["local"] });
  expect(save).toHaveBeenCalledTimes(1);
  expect(save.mock.contexts[0]).toMatchObject({ href: "blob:setup", download: "bot-export.json" });
  const blob = create.mock.calls[0]![0] as Blob;
  expect(blob.type).toBe("application/json");
  const manifest = JSON.parse(await blob.text());
  const bot = { name: "Paper guide", description: "Checks paper.", instructions: "Check the paper size." };
  expect(manifest).toEqual({
    version: 1,
    exportedAt: new Date(manifest.exportedAt).toISOString(),
    bot,
    memory: [],
    routines: [],
    files: [],
    history: [],
  });
  await click("Import or export agents");
  await change(manifest);
  expect(host.textContent).toContain("Rakazo bot setup");
  expect(call).toHaveBeenCalledTimes(2);
  await click("Add one agent");
  expect(call).toHaveBeenLastCalledWith("agents.import", {
    bundle: {
      format: "chausar.agents/2",
      skills: [],
      agents: [
        {
          agent: {
            ...bot,
            network: false,
            tools: ["view.show"],
            skills: [],
            autonomy: "suggest",
            plan_first: true,
          },
          skills: ["@none"],
        },
      ],
    },
  });
});

it("blocks changed, revoked and late downloads after the Hindi review", async () => {
  prefs.set({ ...original, language: "hi" });
  const create = vi.spyOn(URL, "createObjectURL").mockReturnValue("blob:setup");
  const late = Promise.withResolvers<unknown>();
  call
    .mockResolvedValueOnce(portable)
    .mockResolvedValueOnce({ ...portable, agents: [{ agent: { name: "Different" } }] })
    .mockRejectedValueOnce(new Error("Access revoked"))
    .mockReturnValueOnce(late.promise);
  await renderExport();
  await click("एजेंट आयात या निर्यात करें");
  await click("Proof reader");
  await click("Rakazo सेटअप की जाँच करें");
  expect(host.textContent).toContain("निजी जानकारी हटा दें");
  const confirm = "Rakazo सेटअप डाउनलोड करें";
  await click(confirm);
  expect(host.textContent).toContain("एजेंट बदल गया है");
  await click(confirm);
  expect(host.textContent).toContain("Access revoked");
  await click(confirm);
  scope.workspace = "binding";
  await renderExport();
  await act(async () => late.resolve(portable));
  expect(button(confirm)).toBeUndefined();
  expect(call).toHaveBeenCalledTimes(4);
  expect(create).not.toHaveBeenCalled();
});

const openBotFile = () =>
  new File(
    [
      archive([
        {
          name: "openbot-import.json",
          store: true,
          body: JSON.stringify({
            format: "openbot-agent-import",
            version: 1,
            agents: [
              { key: "bind", name: "Binder", description: "Do not send this." },
              {
                key: "proof",
                name: "Proof reader",
                title: "Editor",
                description: "Check margins. <img src='x'>",
                files: "agents/proof/files",
                network: true,
                tools: ["*"],
                instructions: "Do not send this.",
                memories: ["Private note"],
              },
            ],
          }),
        },
        { name: "agents/proof/files/AGENTS.md", body: "Do not send this." },
      ]),
    ],
    "agents.zip",
  );

it("adds only the selected OpenBot profile after local review, edits and a final privacy check", async () => {
  await render();
  await click("Import or export agents");
  await change(openBotFile());
  expect(host.textContent).toContain("OpenBot descriptions");
  expect(host.textContent).not.toMatch(/Include model|Private note/);
  expect(host.find((el) => el.tagName === "IMG")).toHaveLength(0);
  expect(button("Select agents to add").getAttribute("disabled")).not.toBeNull();
  await click("Include Proof reader 2");
  await click("Include Binder");
  expect(button("Add 2 agents")).toBeDefined();
  await click("Include Binder");
  const field = (value: string) =>
    host.find(
      (el) =>
        ["INPUT", "TEXTAREA"].includes(el.tagName) && props<ComponentProps<"input">>(el).value === value,
    )[0]!;
  await edit(field("Proof reader 2"), "Proof reader");
  expect(button("Add one agent").getAttribute("disabled")).not.toBeNull();
  await edit(field("Proof reader"), "Copy editor");
  await edit(field("Check margins. <img src='x'>"), "Review margins.");
  await edit(field("Editor"), "token=private");
  await click("Add one agent");
  expect(host.textContent).toContain("Remove private details");
  expect(call).not.toHaveBeenCalled();
  await edit(field("token=private"), "Reviewer");
  await click("Add one agent");
  expect(call).toHaveBeenCalledExactlyOnceWith("agents.import", {
    bundle: {
      format: "chausar.agents/2",
      skills: [],
      agents: [
        {
          agent: {
            name: "Copy editor",
            role: "Reviewer",
            instructions: "Review margins.",
            tools: ["view.show"],
            skills: [],
            autonomy: "suggest",
            plan_first: true,
            network: false,
          },
          skills: ["@none"],
        },
      ],
    },
  });
});

it("discards a Hindi OpenBot selection on a workspace switch", async () => {
  prefs.set({ ...original, language: "hi" });
  await render();
  await click("एजेंट आयात या निर्यात करें");
  await change(openBotFile());
  expect(host.textContent).toContain("OpenBot के विवरण");
  await click("Binder को शामिल करें");
  expect(button("एक एजेंट जोड़ें")).toBeDefined();
  scope.workspace = "other";
  await render();
  expect(button("एक एजेंट जोड़ें")).toBeUndefined();
  expect(call).not.toHaveBeenCalled();
});

const team = [
  { id: "proof", name: "Proof reader", state: "active" },
  { id: "bind", name: "Binder", state: "active" },
  { id: "fold", name: "Folder", state: "active" },
] as Agent[];
const chats = [
  { id: "shop", workspace_id: "print", kind: "group", state: "active", title: "Print shop" },
  { id: "old", workspace_id: "print", kind: "group", state: "archived", title: "Old shop" },
].map((chat) => ({ ...chat, agent_ids: ["proof", "bind", "gone"] }));
const bundle = {
  format: "chausar.agents/2",
  agents: [
    { agent: { name: "Proof reader", instructions: "Check trim marks.", model: "private-model" } },
    { agent: { name: "Binder", instructions: "Check the binding.", role: "Private role" } },
  ],
};
const renderTeam = () => act(() => root.render(<Transfer team={team} existing={team} />));
// The single agent picker comes first and offers the same names.
const tick = (label: string) =>
  act(async () => {
    const all = host.find((el) => el.tagName === "BUTTON" && el.textContent === label);
    dispatch(host, all.at(-1)!, "click", { button: 0 });
  });

it("exports only the chosen group, resolves a name clash and leaves unticked agents out", async () => {
  const create = vi.spyOn(URL, "createObjectURL").mockReturnValue("blob:group");
  const save = vi.fn();
  const doc = host.ownerDocument;
  const element = doc.createElement.bind(doc);
  doc.createElement = (tag) => Object.assign(element(tag), tag === "a" ? { click: save } : {});
  Object.assign(window, { setTimeout: vi.fn() });
  call.mockImplementation(async (op: string) =>
    op === "conversations.list"
      ? chats
      : op === "agents.export"
        ? bundle
        : { agents: [{ id: "new", name: "Proof reader 2" }], notes: [] },
  );
  await renderTeam();
  await click("Import or export agents");
  await click("Choose several agents");
  expect(host.textContent).not.toContain("Old shop");
  expect(button("Review group setup").getAttribute("disabled")).not.toBeNull();
  await click("Print shop");
  expect(host.textContent).toContain("One member of that chat is not in your agent list.");
  // Ticking a chat adds to the choice. It never removes what was ticked by hand.
  await tick("Folder");
  await click("Print shop");
  await tick("Folder");
  await click("Review group setup");
  expect(call).toHaveBeenLastCalledWith("agents.export", { ids: ["proof", "bind"] });
  expect(host.textContent).toContain("one file for each agent");
  expect(host.textContent).not.toContain("Private role");

  const names = () =>
    host.find((el) => el.tagName === "INPUT" && props<ComponentProps<"input">>(el).type !== "file");
  await edit(names()[1]!, "proof reader");
  expect(host.textContent).toContain("This name is already in use.");
  expect(button("Download Rakazo setup").getAttribute("disabled")).not.toBeNull();
  await edit(names()[1]!, "Binding guide");
  await click("Download Rakazo setup");
  expect(save).toHaveBeenCalledTimes(1);
  expect(save.mock.contexts[0]).toMatchObject({ download: "bot-exports.zip" });
  const blob = create.mock.calls[0]![0] as Blob;
  expect(blob.type).toBe("application/zip");

  await click("Import or export agents");
  call.mockClear();
  await change(new File([await blob.arrayBuffer()], "bot-exports.zip"));
  expect(host.textContent).toContain("One name is already used or repeated.");
  expect(host.textContent).toContain("Name in the export · Proof reader · Already used here");
  await click("Include Proof reader 2");
  expect(host.textContent).not.toContain("is already used or repeated");
  expect(call).not.toHaveBeenCalled();
  await click("Add one agent");
  expect(call).toHaveBeenCalledExactlyOnceWith("agents.import", {
    bundle: {
      format: "chausar.agents/2",
      skills: [],
      agents: [
        {
          agent: {
            name: "Binding guide",
            description: "",
            instructions: "Check the binding.",
            tools: ["view.show"],
            skills: [],
            autonomy: "suggest",
            network: false,
            plan_first: true,
          },
          skills: ["@none"],
        },
      ],
    },
  });
});

it("refuses a Hindi group export when an agent changed or could not be read", async () => {
  prefs.set({ ...original, language: "hi" });
  const create = vi.spyOn(URL, "createObjectURL").mockReturnValue("blob:group");
  const changed = { ...bundle, agents: [bundle.agents[0], { agent: { name: "Different" } }] };
  const replies = [bundle, changed, { ...bundle, agents: [bundle.agents[0]] }];
  call.mockImplementation(async (op: string) => {
    if (op === "conversations.list") throw new Error("Offline");
    return replies.shift();
  });
  await renderTeam();
  await click("एजेंट आयात या निर्यात करें");
  await click("कई एजेंट चुनें");
  expect(host.textContent).toContain("समूह चैट लोड नहीं हो सकीं।");
  await tick("Proof reader");
  await tick("Binder");
  await click("समूह के सेटअप की जाँच करें");
  const confirm = "Rakazo सेटअप डाउनलोड करें";
  await click(confirm);
  expect(host.textContent).toContain("एजेंट बदल गया है");
  await click(confirm);
  expect(host.textContent).toContain("टीम बदल गई है");
  expect(create).not.toHaveBeenCalled();
});
