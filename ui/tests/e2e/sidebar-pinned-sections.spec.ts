import type { Page } from "@playwright/test";
import type { Agent, Conversation, Pairing } from "../../src/contracts";
import { expect, test, type Stage } from "./fixtures";

const english = {
  main: "Main",
  create: "New sidebar folder",
  name: "Folder name",
  pin: "Pin",
  pinToTop: "Pin to top",
  pinned: "Pinned",
  move: "Move to folder",
  unassigned: "Unassigned",
  proofs: "Print proofs",
  dispatch: "Dispatch",
  agent: "Kiran",
  chat: "Print schedule",
  extra: "Meera",
};
const hindi = {
  main: "मुख्य",
  create: "साइडबार में नया फ़ोल्डर",
  name: "फ़ोल्डर का नाम",
  pin: "पिन करें",
  pinToTop: "सबसे ऊपर पिन करें",
  pinned: "पिन किया हुआ",
  move: "फ़ोल्डर में ले जाएँ",
  unassigned: "बिना ज़िम्मेदार के",
  proofs: "छपाई के नमूने",
  dispatch: "भेजने की तैयारी",
  agent: "किरण",
  chat: "छपाई की समयसारणी",
  extra: "मीरा",
};

function sidebar(page: Page, words = english) {
  const nav = page.getByRole("navigation", { name: words.main });
  const button = (name: string) => nav.getByRole("button", { name, exact: true });
  const group = (name: string) => nav.getByRole("group", { name, exact: true });
  const item = (name: string) => page.getByRole("menuitem", { name, exact: true });
  const choose = async (name: string, action: string, option: string) => {
    await button(name).press("Shift+F10");
    await item(action).press("ArrowRight");
    await item(option).press("Enter");
    await expect(page.getByRole("menu")).toHaveCount(0);
  };
  const create = async (name: string) => {
    await button(words.create).press("Enter");
    const field = page.getByRole("textbox", { name: words.name });
    await field.fill(name);
    await field.press("Enter");
    await expect(button(words.create)).toBeFocused();
  };
  return { button, group, choose, create };
}

async function roster(app: Stage, workspace: string, words: typeof english) {
  const agent = (await app.call("agents.create", { name: words.agent }, workspace)) as Agent;
  const extra = (await app.call("agents.create", { name: words.extra }, workspace)) as Agent;
  const chat = (await app.call(
    "conversations.create",
    { kind: "group", title: words.chat, agent_ids: [agent.id] },
    workspace,
  )) as Conversation;
  return { agent, extra, chat };
}

for (const [language, words] of [
  ["en", english],
  ["hi", hindi],
] as const) {
  test(`${language} desktop files pinned agents and groups together with drag and keyboard`, async ({
    app,
    page,
  }) => {
    const workspace = await app.workspace("Sample print studio");
    const { agent, chat } = await roster(app, workspace, words);
    await app.call("agents.update", { id: agent.id, pinned: true }, workspace);
    await page.setViewportSize({ width: 1400, height: 900 });
    await page.addInitScript((language) => {
      localStorage.setItem("chausar.prefs", JSON.stringify({ language }));
    }, language);
    await app.open(page, "/files", workspace);

    const { group, button, choose, create } = sidebar(page, words);
    const proofs = group(words.proofs);
    const dispatch = group(words.dispatch);
    const proofRow = (name: string) => proofs.getByRole("button", { name, exact: true });
    await create(words.proofs);
    await create(words.dispatch);
    await choose(words.extra, words.move, words.proofs);
    await choose(words.chat, words.move, words.proofs);
    await choose(words.chat, words.pin, words.pinToTop);
    await choose(words.agent, words.pin, words.pinToTop);
    await expect(group(words.pinned).getByRole("listitem")).toHaveCount(2);

    await button(words.proofs).press("Space");
    await expect(button(words.proofs)).toHaveAttribute("aria-expanded", "false");
    await choose(words.agent, words.move, words.proofs);
    await expect(proofRow(words.agent)).toBeFocused();
    await expect(proofRow(words.agent)).toHaveAccessibleDescription(words.pinned);

    // The top-pinned group's stored return folder is already Proofs.
    await button(words.chat).dragTo(button(words.proofs));
    await expect(proofRow(words.chat)).toHaveAccessibleDescription(words.pinned);
    await expect(group(words.pinned)).toHaveCount(0);
    await button(words.chat).dragTo(button(words.dispatch));
    await expect(dispatch.getByRole("button", { name: words.chat, exact: true })).toHaveAccessibleDescription(
      words.pinned,
    );
    await choose(words.chat, words.move, words.proofs);

    await page.reload();
    await expect(proofs.getByRole("listitem")).toHaveCount(3);
    await expect(proofs.getByRole("listitem").last()).toContainText(words.extra);
    await expect(proofRow(words.agent)).toHaveAccessibleDescription(words.pinned);
    await expect(proofRow(words.chat)).toHaveAccessibleDescription(words.pinned);
    await expect(button(words.agent)).toHaveCount(1);
    await expect(button(words.chat)).toHaveCount(1);
    await expect(dispatch.getByRole("listitem")).toHaveCount(0);

    await choose(words.chat, words.move, words.unassigned);
    await expect(
      group(words.unassigned).getByRole("button", { name: words.chat, exact: true }),
    ).toBeVisible();
    await expect(button(words.chat)).not.toHaveAccessibleDescription(words.pinned);
    await button(words.chat).press("Enter");
    await expect(page).toHaveURL(`${app.url}/chat/${chat.id}`);
    await expect(app.call("agents.get", { id: agent.id }, workspace)).resolves.toMatchObject({
      pinned: true,
    });
    await expect(app.call("conversations.get", { id: chat.id }, workspace)).resolves.toMatchObject({
      pinned: false,
      agent_ids: [agent.id],
    });
  });
}

test("named pin placement is personal and the sidebar drops agent and group rows when access is revoked", async ({
  app,
  page,
}) => {
  const workspace = await app.workspace("Sample lettering studio");
  const { agent, extra } = await roster(app, workspace, english);
  const invite = (await app.call("devices.pair_start", {
    name: "Proofreader tablet",
    role: "member",
    workspaces: [workspace],
  })) as Pairing;
  const paired = await page.request.post(`${app.url}/api/pair`, { data: { code: invite.code } });
  expect(paired.ok()).toBe(true);
  const { ok } = (await paired.json()) as { ok: { device_id: string; token: string } };
  const grant = (agents: Record<string, "view">) =>
    app.call("devices.set_agents", { id: ok.device_id, workspace_id: workspace, agents }, workspace);
  const allowed = { [agent.id]: "view", [extra.id]: "view" } as const;
  await grant(allowed);

  await page.setViewportSize({ width: 1400, height: 900 });
  await app.open(page, "/files", workspace);
  const { group, button, choose, create } = sidebar(page);
  await create("Owner proofs");
  await choose(english.agent, english.pin, english.pinToTop);
  await choose(english.agent, english.move, "Owner proofs");
  await page.goto(`${app.url}/files?member=1#token=${ok.token}`);
  await expect(button(english.agent)).toBeVisible();
  await expect(button(english.chat)).toBeVisible();
  await expect(group("Owner proofs")).toHaveCount(0);
  await expect(button(english.agent)).not.toHaveAccessibleDescription(english.pinned);
  await create("Member proofs");
  for (const name of [english.agent, english.chat]) {
    await choose(name, english.pin, english.pinToTop);
    await choose(name, english.move, "Member proofs");
  }
  const proofs = group("Member proofs");
  await expect(proofs.getByRole("listitem")).toHaveCount(2);

  await grant({ [extra.id]: "view" });
  await expect(button(english.extra)).toBeVisible();
  await expect(button(english.agent)).toHaveCount(0);
  await expect(button(english.chat)).toHaveCount(0);
  await page.reload();
  await expect(proofs).toBeVisible();
  await expect(proofs.getByRole("listitem")).toHaveCount(0);
  await grant(allowed);
  for (const name of [english.agent, english.chat]) {
    await expect(proofs.getByRole("button", { name, exact: true })).toHaveAccessibleDescription(
      english.pinned,
    );
  }
});
