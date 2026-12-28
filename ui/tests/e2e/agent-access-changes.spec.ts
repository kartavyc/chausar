import type { Agent, Conversation, Device, Me, Pairing } from "../../src/contracts";
import { desktopComputers } from "./computers";
import { expect, KEYS, test } from "./fixtures";
import { caller } from "./seed";

test("desktop access changes take effect in an open chat and a second tab", async ({
  fresh,
  page: owner,
  browser,
}) => {
  test.setTimeout(60_000);
  const workspace = await fresh.workspace("Sample access studio");
  await fresh.call("providers.connect", { id: "openai", key: KEYS.good });
  const agent = (await fresh.call("agents.create", { name: "Sample reviewer" }, workspace)) as Agent;
  const chat = (await fresh.call(
    "conversations.create",
    { title: "Private review", agent_ids: [agent.id] },
    workspace,
  )) as Conversation;
  const name = "Sample access tablet";
  const invitation = (await fresh.call("devices.pair_start", {
    name,
    role: "member",
    workspaces: [workspace],
  })) as Pairing;
  const response = await fetch(fresh.url + "/api/pair", {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ code: invitation.code, name }),
  });
  expect(response.ok).toBe(true);
  const { ok } = (await response.json()) as { ok: { token: string; device_id: string } };
  await fresh.call("devices.set_agents", {
    id: ok.device_id,
    workspace_id: workspace,
    agents: { [agent.id]: "chat" },
  });
  const call = caller(fresh.url, ok.token);
  const member = await browser.newPage();
  const stale = await browser.newPage();
  try {
    for (const tab of [member, stale]) {
      await tab.addInitScript(
        ({ host, url, token, workspace }) => {
          sessionStorage.setItem("chausar.window-workspace." + host, workspace);
          localStorage.setItem(
            "chausar.servers",
            JSON.stringify({ servers: [{ id: host, name: "Sample studio", url, token }], current: host }),
          );
        },
        { host: new URL(fresh.url).host, url: fresh.url, token: ok.token, workspace },
      );
      await tab.goto(fresh.url + "/chat/" + chat.id);
      await expect(tab.getByRole("textbox", { name: "Message " + agent.name, exact: true })).toBeVisible();
    }
    const privateText = "Please review the fictional studio notes";
    const composer = member.getByRole("textbox", { name: "Message " + agent.name, exact: true });
    await composer.fill(privateText);
    await composer.press("Enter");
    await expect(member.getByText("Here is a short answer.", { exact: true })).toBeVisible();
    await expect(stale.getByText(privateText, { exact: true })).toBeVisible();

    await desktopComputers(owner, fresh, workspace, []);
    await owner.goto("http://tauri.localhost/settings/devices");
    const menu = owner.getByRole("button", { name: "Change " + name, exact: true });
    const dialog = owner.getByRole("dialog", { name: "Agents " + name + " can use" });
    const change = async (value: string) => {
      await menu.click();
      await owner.getByRole("menuitem", { name: "Agents it can use", exact: true }).click();
      await dialog.getByRole("combobox", { name: agent.name, exact: true }).click();
      await owner.getByRole("option", { name: value, exact: true }).click();
      await dialog.getByRole("button", { name: "Save", exact: true }).click();
      await expect(dialog).toHaveCount(0);
    };
    const checkGrant = async (grants: NonNullable<Me["agents"]>) => {
      const devices = (await fresh.call("devices.list")) as Device[];
      expect(devices.find((device) => device.id === ok.device_id)?.agents).toEqual({ [workspace]: grants });
      expect((await call("people.me", {}, workspace)) as Me).toMatchObject({
        role: "member",
        agents: grants,
      });
    };
    const readOnly = "You can look here. Only people who may work here can write.";
    await change("Read chats");
    await checkGrant({ [agent.id]: "view" });
    for (const tab of [member, stale]) {
      await expect(tab.getByText(readOnly, { exact: true })).toBeVisible();
      await expect(tab.getByRole("textbox", { name: "Message " + agent.name, exact: true })).toHaveCount(0);
      await expect(tab.getByText(privateText, { exact: true })).toBeVisible();
    }
    expect(await call("conversations.get", { id: chat.id }, workspace)).toMatchObject({
      agent_access: "view",
    });
    await stale.reload();
    await expect(stale.getByText(readOnly, { exact: true })).toBeVisible();

    await change("No access");
    await checkGrant({});
    await expect(call("conversations.get", { id: chat.id }, workspace)).rejects.toThrow(
      /not in this workspace/,
    );
    for (const tab of [member, stale]) {
      await expect(tab.getByRole("main").getByRole("alert")).toContainText("That is not in this workspace.");
      await expect(tab.getByText(privateText, { exact: true })).toHaveCount(0);
      await expect(tab.getByRole("textbox", { name: "Message " + agent.name, exact: true })).toHaveCount(0);
    }
    await stale.reload();
    await expect(stale.getByRole("main").getByRole("alert")).toContainText("That is not in this workspace.");
    await expect(stale.getByText(privateText, { exact: true })).toHaveCount(0);

    await change("Read and chat");
    await checkGrant({ [agent.id]: "chat" });
    await stale.reload();
    await expect(stale.getByText(privateText, { exact: true })).toBeVisible();
    await expect(stale.getByRole("textbox", { name: "Message " + agent.name, exact: true })).toBeVisible();
    expect(await call("conversations.get", { id: chat.id }, workspace)).toMatchObject({
      agent_access: "chat",
    });
  } finally {
    await member.close();
    await stale.close();
  }
});
