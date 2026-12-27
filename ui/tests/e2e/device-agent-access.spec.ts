import type { Agent, Conversation, Device, Pairing } from "../../src/contracts";
import type { AgentAssignments } from "../../src/engine/ops";
import { expect, KEYS, test } from "./fixtures";
import { caller } from "./seed";

test("a paired device can only read, chat with or manage the agents assigned in its workspace", async ({
  fresh,
  page: owner,
  browser,
}) => {
  test.setTimeout(60_000);
  const workspace = await fresh.workspace("Sample print studio");
  const elsewhere = await fresh.workspace("Sample editing room");
  await fresh.call("providers.connect", { id: "openai", key: KEYS.good });
  const agent = (name: string, room = workspace) =>
    fresh.call("agents.create", { name }, room) as Promise<Agent>;
  const reader = await agent("Nila Proofreader");
  const chatter = await agent("Milo Reviewer");
  const manager = await agent("Tavi Coordinator");
  const hidden = await agent("Sora Archivist");
  const other = await agent("Omi Editor", elsewhere);
  const chat = (title: string, ...agents: Agent[]) =>
    fresh.call(
      "conversations.create",
      { title, agent_ids: agents.map((a) => a.id) },
      workspace,
    ) as Promise<Conversation>;
  const readChat = await chat("Proof notes", reader);
  const writeChat = await chat("Review notes", chatter);
  const mixedChat = await chat("Private print review", chatter, hidden);
  const pastReaderChat = await chat("Shared proof notes", chatter, reader);
  await fresh.call("conversations.update", { id: pastReaderChat.id, agent_ids: [chatter.id] }, workspace);

  const name = "Sample studio tablet";
  const invitation = (await fresh.call("devices.pair_start", {
    name,
    role: "member",
    origin: fresh.url,
    workspaces: [workspace, elsewhere],
  })) as Pairing;
  const member = await browser.newPage();
  try {
    await member.addInitScript(
      ([host, id]) => sessionStorage.setItem("chausar.window-workspace." + host, id),
      [new URL(fresh.url).host, workspace] as const,
    );
    await member.goto(invitation.url!);
    await member.getByRole("button", { name: "Join server" }).click();
    const nav = member.getByRole("navigation", { name: "Main" });
    await expect(nav).toBeVisible();
    const token = await member.evaluate(() => {
      const saved = JSON.parse(localStorage.getItem("chausar.servers")!) as {
        servers: { id: string; token: string }[];
      };
      return saved.servers.find((server) => server.id === location.host)!.token;
    });
    const call = caller(fresh.url, token);
    const { device_id: deviceId } = (await call("people.me", {}, workspace)) as { device_id: string };
    const device = async () =>
      ((await fresh.call("devices.list")) as (Device & { agents?: Record<string, AgentAssignments> })[]).find(
        (item) => item.id === deviceId,
      );

    await member.goto(fresh.url + "/agents");
    const memberAgent = (a: Agent) => member.getByRole("link", { name: a.name, exact: true });
    await expect(memberAgent(hidden)).toBeVisible();
    await fresh.open(owner, "/settings/devices", workspace);

    const deviceMenu = owner.getByRole("button", { name: "Change " + name, exact: true });
    const assignments = owner.getByRole("dialog", { name: "Agents " + name + " can use" });
    const agentAccess = assignments.getByRole("combobox", { name: "Agent access" });
    const level = (a: Agent) => assignments.getByRole("combobox", { name: a.name, exact: true });
    const choose = async (field: typeof agentAccess, label: string) => {
      await field.click();
      await owner.getByRole("option", { name: label, exact: true }).click();
    };
    const edit = async () => {
      await deviceMenu.click();
      const item = owner.getByRole("menuitem", { name: "Agents it can use", exact: true });
      await expect(item).toBeVisible();
      await item.click();
      await expect(assignments.getByRole("combobox", { name: "Workspace", exact: true })).toContainText(
        "Sample print studio",
      );
    };
    const save = async () => {
      await assignments.getByRole("button", { name: "Save", exact: true }).click();
      await expect(assignments).toHaveCount(0);
    };
    const checkGrants = async (grants: AgentAssignments) => {
      expect((await device())?.agents).toEqual({ [workspace]: grants });
      const me = (await call("people.me", {}, workspace)) as { role: string; agents: AgentAssignments };
      expect(me.role).toBe("member");
      expect(me.agents).toEqual(grants);
      const visible = (await call("agents.list", {}, workspace)) as Agent[];
      expect(visible.map((a) => a.id).sort()).toEqual(Object.keys(grants).sort());
    };

    await edit();
    await expect(agentAccess).toContainText("All agents its role allows");
    await choose(agentAccess, "Only selected agents");
    await choose(level(reader), "Read chats");
    await choose(level(chatter), "Read and chat");
    await choose(level(manager), "Manage agent");
    await expect(level(hidden)).toContainText("No access");
    await save();
    await checkGrants({ [reader.id]: "view", [chatter.id]: "chat", [manager.id]: "manage" });
    const newcomer = await agent("Ena Finisher");
    await expect(memberAgent(reader)).toBeVisible();
    await expect(memberAgent(chatter)).toBeVisible();
    await expect(memberAgent(manager)).toBeVisible();
    await expect(memberAgent(hidden)).toHaveCount(0);
    expect(await call("agents.get", { id: other.id }, elsewhere)).toMatchObject({ name: other.name });
    await expect(call("conversations.get", { id: mixedChat.id }, workspace)).rejects.toThrow(
      /not in this workspace/,
    );

    const openChat = (c: Conversation) => member.goto(fresh.url + "/chat/" + c.id);
    const main = member.getByRole("main");
    const composer = (a: Agent) => main.getByRole("textbox", { name: "Message " + a.name, exact: true });
    const readOnly = main.getByText("You can look here. Only people who may work here can write.", {
      exact: true,
    });
    await openChat(readChat);
    await expect(readOnly).toBeVisible();
    await expect(composer(reader)).toHaveCount(0);
    await expect(nav.getByRole("button", { name: "New chat with " + reader.name, exact: true })).toHaveCount(
      0,
    );
    await expect(nav.getByRole("button", { name: "New chat with " + chatter.name, exact: true })).toHaveCount(
      1,
    );
    await expect(nav.getByRole("button", { name: newcomer.name, exact: true })).toHaveCount(0);
    await openChat(pastReaderChat);
    await expect(main.getByRole("heading", { name: "Shared proof notes" })).toBeVisible();
    await expect(readOnly).toBeVisible();
    await expect(composer(chatter)).toHaveCount(0);
    expect(await call("conversations.get", { id: pastReaderChat.id }, workspace)).toMatchObject({
      agent_ids: [chatter.id],
      agent_access: "view",
    });

    const profile = (a: Agent) => member.goto(fresh.url + "/agents/" + a.id);
    const more = main.getByRole("button", { name: "More", exact: true });
    const pause = member.getByRole("menuitem", { name: "Pause", exact: true });
    await profile(chatter);
    await expect(main.getByRole("button", { name: "Message", exact: true })).toBeVisible();
    await more.click();
    await expect(member.getByRole("menuitem", { name: "Chat history" })).toBeVisible();
    await expect(pause).toHaveCount(0);
    await member.keyboard.press("Escape");
    await openChat(writeChat);
    await main.getByRole("button", { name: "More for this conversation" }).click();
    await expect(member.getByRole("menuitem", { name: "Rename", exact: true })).toBeVisible();
    await expect(pause).toHaveCount(0);
    await member.keyboard.press("Escape");
    await composer(chatter).fill("Please check the fictional print notes");
    await composer(chatter).press("Enter");
    await expect(main.getByText("Here is a short answer.", { exact: true })).toBeVisible();
    await owner.goto(fresh.url + "/chat/" + writeChat.id);
    await expect(owner.getByText("Please check the fictional print notes", { exact: true })).toBeVisible();
    await owner.goto(fresh.url + "/settings/devices");

    await profile(manager);
    await expect(main.getByRole("heading", { name: manager.name })).toBeVisible();
    await more.click();
    await pause.click();
    await expect(main.getByText("Paused", { exact: true }).first()).toBeVisible();
    await expect
      .poll(() => fresh.call("agents.get", { id: manager.id }, workspace))
      .toMatchObject({
        state: "paused",
      });

    await owner.reload();
    await edit();
    await expect(level(reader)).toContainText("Read chats");
    await expect(level(chatter)).toContainText("Read and chat");
    await expect(level(manager)).toContainText("Manage agent");
    await expect(level(newcomer)).toContainText("No access");
    await choose(level(chatter), "Read chats");
    await choose(level(manager), "No access");
    await save();
    await checkGrants({ [reader.id]: "view", [chatter.id]: "view" });
    // The revoked profile was open during the change. Reconnect must discard it.
    await expect(main.getByRole("alert")).toContainText("That is not in this workspace.");
    await expect(main.getByRole("heading", { name: manager.name })).toHaveCount(0);
    await openChat(writeChat);
    await expect(readOnly).toBeVisible();
    await member.reload();
    await expect(readOnly).toBeVisible();
    await expect(main.getByText("Please check the fictional print notes", { exact: true })).toBeVisible();
    await expect(composer(chatter)).toHaveCount(0);
    await expect(nav.getByRole("button", { name: manager.name, exact: true })).toHaveCount(0);

    await edit();
    await expect(level(chatter)).toContainText("Read chats");
    await expect(level(manager)).toContainText("No access");
    await choose(level(reader), "No access");
    await choose(level(chatter), "No access");
    await save();
    await checkGrants({});
    await expect(main.getByRole("alert")).toContainText("That is not in this workspace.");
    await member.reload();
    await expect(main.getByRole("alert")).toContainText("That is not in this workspace.");

    await deviceMenu.click();
    await owner.getByRole("menuitem", { name: "Remove", exact: true }).click();
    const removal = owner.getByRole("dialog", { name: "Remove " + name + "?" });
    await removal.getByRole("button", { name: "Remove", exact: true }).click();
    await expect(deviceMenu).toHaveCount(0);
    expect((await device())?.revoked_at).toEqual(expect.any(Number));
    const signedOut = member.getByRole("heading", { name: /does not know this device/ });
    await expect(signedOut).toBeVisible();
    await member.reload();
    await expect(signedOut).toBeVisible();

    await owner.goto(fresh.url + "/agents");
    for (const a of [reader, chatter, manager, hidden, newcomer])
      await expect(owner.getByRole("link", { name: a.name, exact: true })).toBeVisible();
  } finally {
    await member.close();
  }
});
