import AxeBuilder from "@axe-core/playwright";
import type { Page } from "@playwright/test";
import type { Agent, Conversation, Pairing } from "../../src/contracts";
import { expect, test, type Stage } from "./fixtures";

async function join(app: Stage, ws: string, name: string, role: "member" | "viewer" = "member") {
  const { code } = (await app.call("devices.pair_start", { name, role, workspaces: [ws] })) as Pairing;
  const result = await fetch(app.url + "/api/pair", {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ code }),
  });
  expect(result.ok).toBe(true);
  return (await result.json()).ok as { token: string; device_id: string };
}

function sidebar(page: Page) {
  const nav = page.getByRole("navigation", { name: "Main" });
  const button = (name: string) => nav.getByRole("button", { name, exact: true });
  const group = (name: string) => nav.getByRole("group", { name, exact: true });
  const menu = (name: string) => page.getByRole("menuitem", { name, exact: true });
  const choose = async (name: string, action: string, option?: string) => {
    await expect(page.getByRole("menu")).toHaveCount(0);
    await button(name).press("Shift+F10");
    if (option) {
      await menu(action).press("ArrowRight");
      await menu(option).press("Enter");
    } else await menu(action).press("Enter");
    await expect(page.getByRole("menu")).toHaveCount(0);
  };
  const save = async (name: string) => {
    const field = page.getByRole("textbox", { name: "Folder name" });
    await field.fill(name);
    await field.press("Enter");
    await expect(field).toBeHidden();
  };
  const create = async (name: string, parent?: string) => {
    if (parent) await choose(parent, "New subfolder");
    else await button("New sidebar folder").click();
    await save(name);
    // Let the closing dialog return keyboard focus before sending the next shortcut.
    if (!parent) await expect(button("New sidebar folder")).toBeFocused();
  };
  return { nav, button, group, menu, choose, save, create };
}

test("three levels combine agents, channels and people without copying chats or changing shared pins", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Clay studio");
  const agent = (await app.call("agents.create", { name: "Kiran", folder: "Original" }, ws)) as Agent;
  await app.call("agents.update", { id: agent.id, pinned: true }, ws);
  const chat = (await app.call(
    "conversations.create",
    { kind: "group", title: "Kiln schedule", agent_ids: [agent.id] },
    ws,
  )) as Conversation;
  const member = await join(app, ws, "Meera");
  await app.open(page, "/files", ws);
  const { nav, button, group, menu, choose, save, create } = sidebar(page);
  await expect(group("People")).toBeVisible();
  await choose("Channels", "Move up");
  await expect(group("Unassigned").getByRole("group").first()).toHaveAccessibleName("Channels");
  await create("Commissions");
  await create("Autumn", "Commissions");
  await create("Week one", "Autumn");
  await button("Week one").press("Shift+F10");
  await expect(menu("Rename folder")).toBeVisible();
  await expect(menu("New subfolder")).toHaveCount(0);
  await page.keyboard.press("Escape");
  await expect(page.getByRole("menu")).toHaveCount(0);
  await choose("Week one", "Rename folder");
  await save("Dispatch");
  await choose("Kiran", "Move to folder", "Commissions / Autumn / Dispatch");
  await button("Kiln schedule").dragTo(button("Dispatch"));
  const leaf = group("Commissions")
    .getByRole("group", { name: "Autumn" })
    .getByRole("group", { name: "Dispatch" });
  await expect(leaf.getByRole("button", { name: "Kiln schedule", exact: true })).toBeVisible();
  await nav.getByRole("link", { name: "Meera" }).press("Shift+F10");
  await menu("Move to folder").press("ArrowRight");
  await menu("Commissions / Autumn / Dispatch").press("Enter");
  await expect(leaf.getByRole("link", { name: "Meera" })).toBeVisible();
  await choose("Kiln schedule", "Pin", "Pin in folder");
  await expect(leaf.getByRole("listitem").first()).toContainText("Kiln schedule");
  await choose("Kiran", "Pin", "Pin to top");
  await expect(group("Pinned")).toContainText("Kiran");
  await choose("Kiran", "Pin", "Unpin");
  await expect(leaf).toContainText("Kiran");
  await choose("Commissions", "Duplicate folder");
  await save("Next quarter");
  await expect(group("Next quarter").getByRole("group", { name: "Dispatch" })).toBeVisible();
  await expect(group("Next quarter").getByRole("listitem")).toHaveCount(0);
  await expect(button("Kiran")).toHaveCount(1);
  await group("Commissions").getByRole("button", { name: "Autumn", exact: true }).press("Shift+F10");
  await menu("Delete folder").click();
  await page
    .getByRole("dialog", { name: "Delete folder" })
    .getByRole("button", { name: "Delete folder" })
    .click();
  await expect(group("Commissions").getByRole("group", { name: "Autumn" })).toHaveCount(0);
  await expect(group("Commissions").getByRole("group", { name: "Dispatch" })).toContainText("Kiran");
  await choose("Kiran", "Move to folder", "Unassigned");
  await expect(group("Unassigned")).toContainText("Kiran");
  await button("Kiln schedule").click();
  await expect(page).toHaveURL(app.url + "/chat/" + chat.id);
  await expect(app.call("agents.get", { id: agent.id }, ws)).resolves.toMatchObject({
    pinned: true,
    folder: "Original",
  });
  await expect(app.call("conversations.get", { id: chat.id }, ws)).resolves.toMatchObject({ pinned: false });
  const storage = await page.evaluate(() => JSON.stringify([localStorage, sessionStorage]));
  for (const text of [
    "Meera",
    "Kiran",
    "Original",
    "Kiln schedule",
    "Commissions",
    "Dispatch",
    "Next quarter",
  ])
    expect(storage).not.toContain(text);
  await page.reload();
  await expect(group("Commissions").getByRole("link", { name: "Meera" })).toBeVisible();
  await expect(group("Commissions").getByRole("listitem").first()).toContainText("Kiln schedule");
  await expect(group("Next quarter").getByRole("group", { name: "Dispatch" })).toBeVisible();
  await expect(group("Commissions").getByRole("group", { name: "Autumn" })).toHaveCount(0);
  await app.call("devices.revoke", { id: member.device_id });
  await expect(nav.getByRole("link", { name: "Meera" })).toHaveCount(0);
  await app.call("conversations.archive", { id: chat.id }, ws);
  await expect(button("Kiln schedule")).toHaveCount(0);
});

test("drag and keyboard order survive reload and moves reject cycles and deep subtrees", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Drawing");
  await app.call("agents.create", { name: "Tara" }, ws);
  await app.call("agents.create", { name: "Anne" }, ws);
  await app.open(page, "/chat/new", ws);
  const { button, group, menu, choose, create } = sidebar(page);
  await create("Boards");
  await create("Proofs", "Boards");
  await create("Press");
  await create("Tomorrow", "Press");
  await button("Boards").press("Shift+F10");
  await menu("Move to folder").press("ArrowRight");
  await expect(menu("Press")).toBeVisible();
  await expect(menu("Press / Tomorrow")).toHaveCount(0);
  await expect(menu("Boards / Proofs")).toHaveCount(0);
  await page.keyboard.press("Escape");
  await page.keyboard.press("Escape");
  await choose("Tara", "Move to folder", "Boards");
  await choose("Anne", "Move to folder", "Boards");
  const rows = group("Boards").getByRole("listitem");
  const before = await rows.first().textContent();
  await rows.last().dragTo(rows.first(), { targetPosition: { x: 20, y: 3 } });
  await expect(rows.first()).not.toHaveText(before!);
  await choose(before!.includes("Tara") ? "Tara" : "Anne", "Move up");
  await expect(rows.first()).toHaveText(before!);
  await choose("Boards", "Move to folder", "Press");
  await expect(group("Press").getByRole("group", { name: "Boards" })).toContainText("Anne");
  await button("Boards").press("Space");
  await page.reload();
  await expect(button("Boards")).toHaveAttribute("aria-expanded", "false");
  await button("Boards").press("Enter");
  await expect(group("Press").getByRole("listitem").first()).toHaveText(before!);
});

test("switching folder menus by keyboard leaves only the current menu", async ({ app, page }) => {
  const ws = await app.workspace("Print studio");
  await app.open(page, "/files", ws);
  const { button, menu, create } = sidebar(page);
  await create("Layouts");
  await create("Sketches");
  await create("Proofs", "Sketches");

  // Hold any menu exit animation so overlap cannot disappear before the assertions.
  await page.emulateMedia({ reducedMotion: "no-preference" });
  await page.addStyleTag({
    content: '[role="menu"][data-state="closed"] { animation-play-state: paused !important; }',
  });

  await button("Sketches").press("Shift+F10");
  await expect(menu("Rename folder")).toBeVisible();
  await expect(menu("Move to folder")).toBeVisible();
  await button("Proofs").press("Shift+F10");
  await expect(menu("Rename folder")).toBeVisible();
  await expect(menu("Move to folder")).toBeVisible();
  await expect(page.getByRole("menu")).toHaveAccessibleName("More for Proofs");
  await expect(menu("New subfolder")).toBeFocused();

  await page.keyboard.press("Escape");
  await expect(page.getByRole("menu")).toHaveCount(0);
  await expect(button("More for Proofs")).toBeFocused();
});

test("direct navigation preserves pair-specific drafts and a new login sees only its own layout", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Press room");
  const first = await join(app, ws, "Navya");
  const second = await join(app, ws, "Sheela");
  const viewer = await join(app, ws, "Observer", "viewer");
  await app.call("agents.create", { name: "Esha" }, ws);
  await app.open(page, "/files", ws);
  const { nav, button, group, choose, create, menu } = sidebar(page);
  const peer = (name: string) => nav.getByRole("link", { name, exact: true });
  await create("Private schedule");
  await choose("Esha", "Pin", "Pin to top");
  await peer("Navya").press("Enter");
  const draft = page.getByRole("textbox", { name: "Message Navya" });
  await draft.fill("Private working note");
  await peer("Sheela").click();
  await expect(page.getByRole("textbox", { name: "Message Sheela" })).toHaveValue("");
  await peer("Navya").click();
  await expect(draft).toHaveValue("Private working note");
  await expect(page).toHaveURL(app.url + "/chat/people");
  const login = async (token: string) => {
    // Changing only the hash on the same document would leave the previous session running.
    await page.goto(app.url + "/files?visit=" + Date.now() + "#token=" + token);
    await expect(button("Esha")).toBeVisible();
    await expect(group("Pinned")).toHaveCount(0);
    await expect(group("Folder 1")).toHaveCount(0);
    await expect(nav).not.toContainText("Private schedule");
  };
  await login(first.token);
  await expect(peer("Navya")).toHaveCount(0);
  await peer("Sheela").press("Shift+F10");
  await menu("Pin").press("ArrowRight");
  await menu("Pin to top").click();
  await expect(group("Pinned")).toContainText("Sheela");
  await login(second.token);
  await expect(peer("Navya")).toBeVisible();
  await login(viewer.token);
  await expect(group("People")).toHaveCount(0);
  await button("Esha").press("Shift+F10");
  await menu("More").press("ArrowRight");
  await expect(menu("Chat history")).toBeVisible();
  await expect(
    page.getByRole("menuitem", { name: /Delete|Archive|Make a copy|Submit to Marketplace/ }),
  ).toHaveCount(0);
  await page.goto(app.url + "/#token=" + app.token);
  await expect(group("Pinned")).toContainText("Esha");
  await expect(group("Private schedule")).toBeVisible();
  expect(await page.evaluate(() => JSON.stringify([localStorage, sessionStorage]))).not.toContain(
    "Private working note",
  );
});

test("a copied sidebar cannot reveal names in another workspace and damaged names leave the layout usable", async ({
  app,
  page,
}) => {
  const first = await app.workspace("Studios");
  const second = await app.workspace("Shop");
  const { create, group, button } = sidebar(page);
  await app.open(page, "/files", first);
  await create("Do not share this quote");
  await expect(group("Do not share this quote")).toBeVisible();
  await page.evaluate(
    ([from, to]) => {
      const source = Object.keys(localStorage).find(
        (k) => k.startsWith("chausar.sidebar.layout.") && k.includes(from),
      )!;
      const raw = localStorage.getItem(source)!;
      if (!JSON.parse(raw).sealed) throw new Error("Missing protected names");
      localStorage.setItem(source.replace(from, to), raw);
      localStorage.setItem(source, JSON.stringify({ ...JSON.parse(raw), sealed: "broken" }));
    },
    [first, second] as const,
  );
  await app.open(page, "/files", second);
  await expect(group("Folder 1")).toBeVisible();
  await create("Fresh name");
  await page.reload();
  await expect(group("Fresh name")).toBeVisible();
  await expect(button("Do not share this quote")).toHaveCount(0);
  await app.open(page, "/files", first);
  await expect(group("Folder 1")).toBeVisible();
  await create("A new quote");
  await page.reload();
  await expect(group("A new quote")).toBeVisible();
  await expect(button("Do not share this quote")).toHaveCount(0);
});

test("the agent menu opens the existing Marketplace review for this agent without submitting", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Typesetting");
  await app.call("agents.create", { name: "Aditi", instructions: "Check spacing." }, ws);
  await app.open(page, "/chat/new", ws);
  const draft = page.locator("textarea[data-message]").last();
  await draft.fill("Keep this draft");
  const { choose } = sidebar(page);
  await choose("Aditi", "More", "Submit to Marketplace");
  const dialog = page.getByRole("dialog", { name: "New submission" });
  await expect(dialog.getByRole("combobox", { name: "Which" })).toContainText("Aditi");
  await dialog.getByLabel("Release notes").fill("First version");
  await dialog.getByRole("button", { name: "Preview files" }).click();
  await expect(page.getByRole("dialog", { name: "Check what will be shared" })).toContainText("Aditi");
  await page.keyboard.press("Escape");
  await expect(draft).toHaveValue("Keep this draft");
  await expect(app.call("market.submissions", {}, ws)).resolves.toMatchObject({ items: [] });
});

test("a sidebar submission installs the reviewed agent, not later instructions or private chats", async ({
  fresh,
  page,
  browser,
}) => {
  const source = await fresh.workspace("Typesetting");
  const target = await fresh.workspace("Print room");
  const name = "Spacing editor";
  const instructions = "Check the space after each heading.";
  const { id } = (await fresh.call("agents.create", { name, instructions }, source)) as Agent;
  await fresh.call("conversations.create", { agent_ids: [id], title: "Private print order" }, source);
  const receiver = await browser.newPage();
  for (const screen of [page, receiver]) {
    await screen.addInitScript(
      (lookedAround) => localStorage.setItem("chausar.prefs", JSON.stringify({ lookedAround })),
      [source, target],
    );
  }
  await fresh.open(page, "/chat/new", source);
  await sidebar(page).choose(name, "More", "Submit to Marketplace");
  const dialog = page.getByRole("dialog");
  await dialog.getByLabel("Release notes").fill("Check a print proof");
  await dialog.getByRole("button", { name: "Preview files" }).click();
  await dialog.getByRole("button", { name: "Submit for review" }).click();
  await expect(dialog).toBeHidden();
  await fresh.call("agents.update", { id, instructions: "Unpublished changes" }, source);

  await fresh.open(receiver, "/market?view=shared", target);
  const queue = receiver.getByRole("region", { name: "Review queue" });
  await queue.getByRole("button", { name: "Review version" }).click();
  const review = receiver.getByRole("dialog", { name: "Review version" });
  await review.getByRole("combobox", { name: /^Files \(/ }).click();
  await receiver.getByRole("option", { name: "instructions.md" }).click();
  await expect(review.locator("pre")).toHaveText(instructions);
  await review.getByRole("combobox", { name: "Decision" }).click();
  await receiver.getByRole("option", { name: "Approve and share" }).click();
  await review.getByRole("checkbox").check();
  await review.getByRole("button", { name: "Approve and share" }).click();
  await expect(review).toBeHidden();
  await receiver.getByRole("button", { name, exact: true }).click();
  const install = { name: "Install", exact: true };
  await receiver.getByRole("button", install).click();
  await receiver
    .getByRole("dialog", { name: "Install Spacing editor?" })
    .getByRole("button", install)
    .click();
  await expect(receiver.getByRole("dialog", { name: "Spacing editor is installed" })).toBeVisible();
  const team = (await fresh.call("agents.list", {}, target)) as Agent[];
  const copy = team.find((a) => a.name === name)!;
  expect(copy.id).not.toBe(id);
  expect(await fresh.call("agents.get", { id: copy.id }, target)).toMatchObject({
    instructions,
    autonomy: "prepare",
  });
  expect(JSON.stringify(await fresh.call("conversations.list", {}, target))).not.toContain(
    "Private print order",
  );
  await receiver.close();
});

test("Hindi drawer supports a nested move without clipping or exposing labels on disk", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Print shop");
  await app.call("agents.create", { name: "किरण", folder: "बिक्री" }, ws);
  await page.setViewportSize({ width: 360, height: 740 });
  await page.addInitScript(() =>
    localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi", theme: "dark" })),
  );
  await app.open(page, "/files", ws);
  await page
    .getByRole("navigation", { name: "मुख्य" })
    .getByRole("button", { name: "और", exact: true })
    .click();
  const drawer = page.getByRole("dialog", { name: "मुख्य" });
  const button = (name: string) => drawer.getByRole("button", { name, exact: true });
  const menu = (name: string) => page.getByRole("menuitem", { name, exact: true });
  for (const [parent, name] of [
    ["बिक्री", "नई सूची"],
    ["नई सूची", "इस सप्ताह"],
  ] as const) {
    await button(parent + " के लिए और").click();
    await menu("नया उपफ़ोल्डर").click();
    const dialog = page.getByRole("dialog", { name: "नया उपफ़ोल्डर" });
    await dialog.getByRole("textbox").fill(name);
    await dialog.getByRole("button", { name: "सहेजें" }).click();
  }
  await button("किरण के लिए और").click();
  await menu("फ़ोल्डर में ले जाएँ").press("ArrowRight");
  await menu("बिक्री / नई सूची / इस सप्ताह").click();
  await expect(drawer.getByRole("group", { name: "इस सप्ताह" })).toContainText("किरण");
  expect(await drawer.evaluate((el) => el.scrollWidth <= el.clientWidth)).toBe(true);
  const scan = await new AxeBuilder({ page }).include('[role="dialog"]').analyze();
  expect(
    scan.violations.filter((v) => v.impact === "critical" || v.impact === "serious").map((v) => v.id),
  ).toEqual([]);
  expect(await page.evaluate(() => JSON.stringify(localStorage))).not.toContain("इस सप्ताह");
  await button("किरण").click();
  await expect(drawer).toBeHidden();
});
