import type { Agent, Pairing, Skill } from "../../src/contracts";
import { test, expect } from "./fixtures";

test("an installed skill can be given to a single agent, taken away and used from chat", async ({
  app,
  page,
}, info) => {
  const ws = await app.workspace("North press");
  const ref = { kind: "skill", id: "payment-reminder" };
  const { content } = (await app.call("market.get", ref, ws)) as { content: string };
  const { items } = (await app.call("market.install", { ...ref, content }, ws)) as {
    items: { id: string }[];
  };
  const skill = items[0]!.id;
  const helper = (await app.call(
    "agents.create",
    { name: "Invoice desk", skills: ["@none"], tools: ["objects.query"] },
    ws,
  )) as Agent;
  const get = async () => (await app.call("agents.get", { id: helper.id }, ws)) as Agent;
  await app.open(page, "/market?view=installed", ws);
  await page.getByRole("button", { name: "View skill · Payment reminder" }).click();
  const people = page.getByRole("region", { name: "Who can use this skill?" });
  const row = people.getByRole("listitem").filter({ hasText: "Invoice desk" });
  await expect(row.getByText("Not given")).toBeVisible();
  await expect(row.getByRole("button", { name: "Chat" })).toHaveCount(0);
  await row.getByRole("button", { name: "Give" }).click();
  await expect.poll(async () => (await get()).skills).toEqual([skill]);
  await expect(row.getByText("Has it", { exact: true })).toBeVisible();
  await row.scrollIntoViewIfNeeded();
  await page.screenshot({ path: info.outputPath("skill-agents.png") });
  await row.getByRole("button", { name: "Take away" }).click();
  await expect.poll(async () => (await get()).skills).toEqual(["@none"]);
  expect((await get()).tools).toEqual(["objects.query"]);
  await row.getByRole("button", { name: "Give" }).click();
  await row.getByRole("button", { name: "Chat" }).click();
  await expect(page).toHaveURL(app.url + "/chat/new?with=" + helper.id);
  await expect(page.getByRole("textbox", { name: /Message/ }).last()).toBeVisible();
});

test("changing default skills keeps unrelated playbooks out and removing the last item never allows all", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Skills and tools");
  const add = async (name: string, origin?: string) =>
    (await app.call(
      "skills.save",
      { name, description: name + " description", body: "Check customer records", origin },
      ws,
    )) as Skill;
  const ordinary = await add("draft-brief");
  const other = await add("draft-letter");
  const specialized = await add("service-only", "playbook:test");
  await app.call("skills.accept", { id: specialized.id, version: specialized.proposed!.version }, ws);
  const helper = (await app.call(
    "agents.create",
    { name: "Cataloguer", tools: ["objects.query"] },
    ws,
  )) as Agent;
  const get = async () => (await app.call("agents.get", { id: helper.id }, ws)) as Agent;
  await app.open(page, "/agents/" + helper.id + "?tab=may", ws);
  const skills = page.getByRole("region", { name: "Skills", exact: true });
  const item = (s: Skill) => skills.getByRole("listitem").filter({ hasText: s.name });
  await expect(item(specialized).getByText("Not given")).toBeVisible();
  await item(ordinary).getByRole("button", { name: "Take away" }).click();
  await expect(item(ordinary).getByText("Not given")).toBeVisible();
  expect((await get()).skills).toContain(other.id);
  expect((await get()).skills).not.toContain(specialized.id);
  await item(specialized).getByRole("button", { name: "Give" }).click();
  await expect.poll(async () => (await get()).skills).toContain(specialized.id);
  await skills.getByRole("button", { name: "Turn off all skills" }).click();
  await expect.poll(async () => (await get()).skills).toEqual(["@none"]);
  await page.reload();
  await expect(skills.getByText("No skills are available to this agent.")).toBeVisible();
  const restore = skills.getByRole("button", { name: "Use default skills" });
  await restore.click();
  await expect(
    page.getByText(/Skills from playbooks and teaching sessions require an explicit selection/),
  ).toBeVisible();
  await page.keyboard.press("Escape");
  expect((await get()).skills).toEqual(["@none"]);
  // Another owner changes the list while the first is reviewing the old one.
  await restore.click();
  await expect(
    page.getByText(/Skills from playbooks and teaching sessions require an explicit selection/),
  ).toBeVisible();
  await app.call("agents.update", { id: helper.id, skills: [specialized.id] }, ws);
  await page
    .getByRole("alertdialog")
    .or(page.getByRole("dialog"))
    .getByRole("button", { name: "Use default skills" })
    .click();
  await expect(
    page.getByText("This agent’s skills changed. Check them and try again.", { exact: true }),
  ).toBeVisible();
  expect((await get()).skills).toEqual([specialized.id]);
  await expect(item(specialized).getByText("Has it")).toBeVisible();
  await restore.click();
  await page
    .getByRole("alertdialog")
    .or(page.getByRole("dialog"))
    .getByRole("button", { name: "Use default skills" })
    .click();
  await expect(item(other).getByText("Has it")).toBeVisible();
  await expect(item(specialized).getByText("Not given")).toBeVisible();
  await expect(
    page.getByRole("region", { name: "Tools", exact: true }).getByRole("button", { name: /Take away/ }),
  ).toBeDisabled();
  expect((await get()).tools).toEqual(["objects.query"]);
});

test("a paired member can read skill access without changing the team", async ({ app, page }) => {
  const ws = await app.workspace("Shared team");
  const helper = (await app.call("agents.create", { name: "Clerk" }, ws)) as Agent;
  await app.call(
    "skills.save",
    { name: "office-note", description: "Write a note", body: "Keep it short." },
    ws,
  );
  const { code } = (await app.call("devices.pair_start", {
    name: "Reader",
    role: "member",
    workspaces: [ws],
  })) as Pairing;
  const reply = await fetch(app.url + "/api/pair", {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ code }),
  });
  const { ok } = (await reply.json()) as { ok: { token: string } };
  await page.goto(app.url + "/#token=" + ok.token);
  await page.goto(app.url + "/agents/" + helper.id + "?tab=may");
  const skills = page.getByRole("region", { name: "Skills", exact: true });
  await skills
    .getByRole("listitem")
    .filter({ hasText: "office-note" })
    .getByRole("button", { name: "Read" })
    .click();
  const people = page.getByRole("region", { name: "Who can use this skill?" });
  await expect(people.getByText("Clerk")).toBeVisible();
  for (const panel of [skills, people])
    await expect(
      panel.getByRole("button", { name: /Give|Take away|Turn off all|Use default skills/ }),
    ).toHaveCount(0);
});

test("a late agent read cannot undo Give or invalidate the next Turn off all", async ({ app, page }) => {
  const ws = await app.workspace("Access refresh");
  const add = async (name: string) =>
    (await app.call("skills.save", { name, description: name, body: "Review the brief." }, ws)) as Skill;
  const first = await add("client-brief");
  const second = await add("client-letter");
  const { id } = (await app.call("agents.create", { name: "Desk", skills: [first.id] }, ws)) as Agent;
  const saved = async () => ((await app.call("agents.get", { id }, ws)) as Agent).skills;

  let hold = false;
  let release: (() => void) | undefined;
  const notifications: (() => void)[] = [];
  await page.routeWebSocket("**/rpc", (socket) => {
    const server = socket.connectToServer();
    let read: number | undefined;
    socket.onMessage((message) => {
      const f = JSON.parse(String(message));
      if (hold && f.op === "agents.get" && f.input.id === id) {
        hold = false;
        read = f.id;
      }
      server.send(message);
    });
    server.onMessage((message) => {
      const f = JSON.parse(String(message));
      if (read !== undefined && f.id === read && f.ok) {
        read = undefined;
        release = () => socket.send(message);
      } else if (release && f.event?.topic === "agents") {
        // Delay background notifications so another refetch cannot hide the race.
        notifications.push(() => socket.send(message));
      } else socket.send(message);
    });
  });
  await app.open(page, "/agents/" + id + "?tab=may", ws);
  const skills = page.getByRole("region", { name: "Skills", exact: true });
  const row = (s: Skill) => skills.getByRole("listitem").filter({ hasText: s.name });
  await expect(row(second).getByText("Not given")).toBeVisible();
  hold = true;
  // An unrelated edit causes a genuine background read of the previous selection.
  await app.call("agents.update", { id, name: "Letter desk" }, ws);
  await expect.poll(() => !!release).toBe(true);
  await row(second).getByRole("button", { name: "Give" }).click();
  await expect(row(second).getByText("Has it")).toBeVisible();
  expect(await saved()).toEqual([first.id, second.id]);
  release!();
  // This independent refresh follows the delayed response on the same socket.
  // It gives the UI a chance to apply that response without a timed sleep.
  const third = await add("client-outline");
  await expect(row(third).getByText("Not given")).toBeVisible();
  await expect(row(first).getByText("Has it")).toBeVisible();
  await expect(row(second).getByText("Has it")).toBeVisible();
  await skills.getByRole("button", { name: "Turn off all skills" }).click();
  await expect.poll(saved).toEqual(["@none"]);
  release = undefined;
  for (const notify of notifications) notify();
  await expect(skills.getByText("No skills are available to this agent.")).toBeVisible();
});

for (const language of ["en", "hi"]) {
  test(`local skill access, draft, pause and removal keep the same agent and revision (${language})`, async ({
    app,
    page,
  }) => {
    const hi = language === "hi";
    const ws = await app.workspace("Orchard skills");
    const agent = (await app.call(
      "agents.create",
      { name: "Orchard desk", skills: ["@none"], tools: ["objects.query"] },
      ws,
    )) as Agent;
    const skill = (await app.call(
      "skills.save",
      {
        name: "orchard-brief",
        description: "Orchard team notes",
        body: "Review the notes.",
        origin: "skill-file",
        create_only: true,
      },
      ws,
    )) as Skill;
    const saved = async () =>
      ((await app.call("skills.list", {}, ws)) as Skill[]).find((s) => s.id === skill.id);
    const sent: string[] = [];
    page.on("websocket", (socket) =>
      socket.on("framesent", ({ payload }) => {
        if (String(payload).includes("messages.send")) sent.push(String(payload));
      }),
    );
    await page.addInitScript(
      (l) => localStorage.setItem("chausar.prefs", JSON.stringify({ language: l })),
      language,
    );
    const path = "/market?view=installed&q=orchard-brief";
    await app.open(page, "/market?q=orchard-brief", ws);
    const open = () => page.getByText(skill.name, { exact: true }).click();
    await open();
    const dialog = page.getByRole("dialog", { name: skill.name });
    const button = (name: string) => dialog.getByRole("button", { name, exact: true });
    const row = dialog.getByRole("listitem").filter({ hasText: "Orchard desk" });
    await row.getByRole("button", { name: hi ? "दें" : "Give", exact: true }).click();
    await row.getByRole("button", { name: hi ? "चैट" : "Chat", exact: true }).click();
    await expect(page).toHaveURL(app.url + "/chat/new?with=" + agent.id);
    const chip = page.getByRole("button", { name: hi ? "चुना हुआ कौशल हटाएँ" : "Remove requested skill" });
    await expect(chip).toBeVisible();
    await page.reload();
    await expect(chip).toBeVisible();
    expect(sent).toEqual([]);
    await page.goto(app.url + path);
    await open();
    const confirm = async (label: string, action = label) => {
      await button(label).click();
      await page.getByRole("button", { name: action, exact: true }).last().click();
    };
    await confirm(hi ? "कौशल बंद करें" : "Turn off skill");
    await expect.poll(async () => (await saved())?.state).not.toBe("active");
    await confirm(hi ? "कौशल चालू करें" : "Turn on skill");
    await expect.poll(async () => (await saved())?.state).toBe("active");
    expect((await saved())?.current?.id).toBe(skill.current!.id);
    await expect(row.getByRole("button", { name: hi ? "चैट" : "Chat", exact: true })).toBeVisible();
    await confirm(hi ? "कौशल हटाएँ" : "Remove skill", hi ? "हटाएँ" : "Remove");
    await expect.poll(saved).toBeUndefined();
    const updated = (await app.call("agents.get", { id: agent.id }, ws)) as Agent;
    expect(updated.skills).toEqual(["@none"]);
    expect(updated.tools).toEqual(["objects.query"]);
    expect(sent).toEqual([]);
  });
}
