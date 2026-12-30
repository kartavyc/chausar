import { readFile } from "node:fs/promises";
import { caller } from "./seed";
import type {
  AccessChange,
  Agent,
  ChatAudience,
  Conversation,
  Device,
  Pairing,
  Task,
  TaskPerson,
  TransferTeam,
  DeviceTeam,
  Workspace,
} from "../../src/contracts";
import { expect, KEYS, test, type Stage } from "./fixtures";

test("a moved shop keeps namesakes separate across a restart and an invitation", async ({
  fresh,
  second,
  page,
}) => {
  test.setTimeout(90_000);
  for (const host of [fresh, second])
    await host.call("providers.connect", { id: "openai", key: KEYS.good, base_url: host.ai.url });
  const home = await fresh.workspace("Original desk");
  const team = (await fresh.call(
    "devices.team_create",
    {
      id: "print-bench-fixture",
      shared: { name: "Print bench" },
      first_name: "Lee",
      first: { name: "Private sketchbook" },
      second_name: "Meera",
      second: { name: "Private calendar" },
    },
    home,
  )) as DeviceTeam;
  const ws = team.shared_id;
  await fresh.call("conversations.create", { title: "Personal plans" }, team.first_id);
  const elsewhere = await second.workspace("Delivery rounds");
  async function pair(host: Stage, workspace: string, name: string, saved?: { sponsor?: string }) {
    const invitation = (await host.call(
      "devices.pair_start",
      {
        name,
        role: "member",
        workspaces: saved ? [workspace, team.first_id] : [workspace],
        ...(saved && { team_id: team.id, additional_device_for: saved.sponsor }),
      },
      workspace,
    )) as Pairing;
    const response = await page.request.post(host.url + "/api/pair", { data: { code: invitation.code } });
    expect(response.ok()).toBe(true);
    const { ok } = (await response.json()) as { ok: { device_id: string; token: string } };
    const reply = await page.request.post(host.url + "/api/op/tasks.people", {
      headers: { authorization: "Bearer " + ok.token, "x-chausar-workspace": workspace },
      data: {},
    });
    const { ok: people } = (await reply.json()) as { ok: TaskPerson[] };
    return { person: people.find((p) => p.mine)!, id: ok.device_id, call: caller(host.url, ok.token) };
  }
  await pair(second, elsewhere, "Delivery only");
  // A third Lee is on the old team but has no work to bring over.
  await pair(fresh, ws, "Lee");
  const bot = (await fresh.call("agents.create", { name: "Stock clerk", wait_for_ai: true }, ws)) as Agent;
  const chat = (await fresh.call(
    "conversations.create",
    { kind: "group", title: "Shop notes", agent_ids: [bot.id] },
    ws,
  )) as Conversation;
  for (const title of ["Red proof", "Blue proof"]) {
    const { person, id, call } = await pair(fresh, ws, "Lee", title === "Red proof" ? {} : undefined);
    if (title === "Red proof") {
      const linked = await pair(fresh, ws, "Lee", { sponsor: id });
      expect(linked.person.key).toBe(person.key);
    }
    const [audience] = (await call("people.audiences", { for_post: true }, ws)) as ChatAudience[];
    await call(
      "messages.post_to_team",
      {
        conversation_id: chat.id,
        text: title + " ready",
        request_id: crypto.randomUUID(),
        expected_agents: [bot.id],
        expected_access: audience!.review!.revision,
      },
      ws,
    );
    await fresh.call(
      "tasks.create_for_person",
      { task: { title }, person: { name: person.name, key: person.key } },
      ws,
    );
  }
  await fresh.call(
    "routines.save",
    {
      title: "Thursday count",
      paused: true,
      schedule: { every: "1w" },
      do: { agent_id: bot.id, prompt: "Count stock." },
    },
    ws,
  );
  await fresh.call("servers.add", { name: "Second desk", url: second.url, token: second.token }, home);
  await fresh.open(page, "/settings/servers", home);
  await page.getByRole("button", { name: "Give work to it" }).click();
  const give = page.getByRole("dialog", { name: "Give work to Second desk" });
  await give.getByRole("combobox").click();
  await page.getByRole("option", { name: "Print bench", exact: true }).click();
  await expect(give).toContainText("Access, personal sign-ins, private chats and computers stay here.");
  await give.getByRole("button", { name: "Give it", exact: true }).click();
  await expect(give).toHaveCount(0, { timeout: 30_000 });
  await expect
    .poll(async () => await fresh.call("servers.workers", {}, home))
    .toMatchObject([{ state: "working", workspace_id: ws }]);
  expect(await second.call("devices.teams", {}, ws)).toEqual([]);
  expect(JSON.stringify(await second.call("workspaces.list"))).not.toContain("Private sketchbook");
  expect(JSON.stringify(await second.call("conversations.list", {}, ws))).not.toContain("Personal plans");
  const read = () => second.call("transfer.review_team", {}, ws) as Promise<TransferTeam>;
  expect((await read()).authors).toHaveLength(3);
  expect((await read()).candidates).toEqual([]);
  expect(await second.call("transfer.review_team", {}, elsewhere)).toBeNull();
  await second.open(page, "/settings/data", ws);
  const region = page.getByRole("region", { name: "Review the team after moving Print bench" });
  await expect(region).toContainText("Paused routines · Thursday count");
  await expect(region).not.toContainText("Delivery only");
  const red = region.locator("fieldset").filter({ hasText: "Red proof" });
  await expect(red).toContainText("No matching name here.");
  await red.getByRole("button", { name: "Decide later" }).click();
  await expect(red).toContainText("Saved for later.");
  await region.getByRole("link", { name: "Review access or invite a teammate" }).click();
  await expect(page).toHaveURL(/settings\/devices\?show=paired-devices/);
  await page.goto("about:blank");
  await second.kill();
  await second.restart();
  const other = await pair(second, ws, "Lee");
  const chosen = await pair(second, ws, "Lee");
  const devices = () => second.call("devices.list", {}, ws) as Promise<Device[]>;
  const log = () => second.call("devices.history", {}, ws) as Promise<AccessChange[]>;
  const original = (await devices()).find((device) => device.id === chosen.id)?.history_ref;
  expect(original).toBeTruthy();
  const joined = (await log()).filter((entry) => entry.identity?.device_ref === original);
  expect(joined).toMatchObject([{ kind: "joined", device: "Lee" }]);
  const candidates = JSON.stringify((await read()).candidates);
  for (const device of [other, chosen]) {
    expect(candidates).not.toContain(device.id);
    expect(candidates).toContain(device.id.slice(-8));
  }

  async function setLanguage(language: "en" | "hi") {
    await page.evaluate(
      (language) =>
        localStorage.setItem(
          "chausar.prefs",
          JSON.stringify({ ...JSON.parse(localStorage.getItem("chausar.prefs") ?? "{}"), language }),
        ),
      language,
    );
    await page.reload();
  }
  const hindi = page.getByRole("region", { name: "Print bench को यहाँ लाने के बाद टीम जाँचें" });
  async function chooseLee(name: string, language: "en" | "hi") {
    const hi = language === "hi";
    const review = hi ? hindi : region;
    const paired = page.getByRole("region", { name: hi ? "इस Chausar से जुड़े" : "Paired with this Chausar" });
    const code = (id: string) => (hi ? "डिवाइस " : "Device ") + id.slice(-8);
    for (const device of [other, chosen]) {
      const row = paired.getByRole("listitem").filter({ hasText: code(device.id) });
      await expect(row.getByText(name, { exact: true })).toBeVisible();
    }
    await page.goto(second.url + "/settings/data");
    const history = review.locator("fieldset").filter({
      hasText: hi ? "सौंपने के लिए कोई खुला काम नहीं है।" : "No open tasks to assign.",
    });
    await expect(history).toHaveCount(1);
    await expect(history.getByRole("combobox")).toHaveCount(0);
    await expect(history.getByRole("button")).toHaveCount(0);
    const field = review.locator("fieldset").filter({ hasText: "Red proof" });
    await expect(field).toContainText(hi ? "इस नाम के कई साथी हैं।" : "Several teammates have this name.");
    const select = field.getByRole("combobox", {
      name: hi ? "इस व्यवसाय में साथी" : "Teammate in this business",
    });
    await expect(select).toHaveValue("");
    await expect(select.locator("option")).toHaveCount(3);
    const option = (id: string) => select.getByRole("option", { name: name + " · " + code(id) });
    await expect(option(other.id)).toHaveCount(1);
    const label = await option(chosen.id).innerText();
    await select.selectOption({ label });
    await expect(select.locator("option:checked")).toHaveText(label);
    return select;
  }

  await second.open(page, "/settings/devices", ws);
  const select = await chooseLee("Lee", "en");
  await expect(red).toContainText("Saved for later.");
  await second.call("devices.rename", { id: chosen.id, name: "Lee at the bench" }, ws);
  await red.getByRole("button", { name: "Match and assign listed tasks" }).click();
  await expect(region).toContainText("The team or the work changed.");
  await expect(select).toHaveValue("");
  const tasks = () => second.call("tasks.list", {}, ws) as Promise<Task[]>;
  expect((await tasks()).some((t) => t.responsibility)).toBe(false);

  // Keep the names identical for the fresh choice, too.
  await second.call("devices.rename", { id: other.id, name: "Lee at the bench" }, ws);
  await page.setViewportSize({ width: 360, height: 780 });
  await setLanguage("hi");
  await hindi.getByRole("link", { name: "पहुँच जाँचें या साथी को न्योता दें" }).click();
  await chooseLee("Lee at the bench", "hi");
  await hindi
    .locator("fieldset")
    .filter({ hasText: "Red proof" })
    .getByRole("button", { name: "मिलान करके सूची के काम सौंपें" })
    .click();
  await expect(hindi).toContainText("रुके हुए नियमित काम · Thursday count");
  await expect(hindi.getByRole("status").filter({ hasText: "से मिलान हुआ" })).toContainText(
    "Lee at the bench · डिवाइस " + chosen.id.slice(-8),
  );
  expect(await hindi.evaluate((el) => el.scrollWidth - el.clientWidth)).toBeLessThanOrEqual(1);
  await setLanguage("en");
  await expect(region).toContainText("Matched with Lee at the bench · Device " + chosen.id.slice(-8));
  await expect(region).toContainText("Tasks assigned during this move · 1");
  const blue = region.locator("fieldset").filter({ hasText: "Blue proof" });
  await expect(blue.getByRole("combobox").locator("option")).toHaveCount(2);
  await expect(
    blue.getByRole("option", { name: "Lee at the bench · Device " + other.id.slice(-8) }),
  ).toHaveCount(1);
  const work = await tasks();
  expect(work).toHaveLength(2);
  expect(work.find((t) => t.title === "Red proof")?.responsibility?.person_key).toBe(chosen.person.key);
  expect(work.find((t) => t.title === "Blue proof")?.responsibility).toBeFalsy();
  expect(((await second.call("workspaces.list")) as Workspace[]).filter((w) => w.id === ws)).toHaveLength(1);
  expect(await second.call("runs.list", {}, ws)).toEqual([]);

  // Matching open work changes no grants. Reusing a display name after
  // removal must not move either the earlier match or its history.
  expect((await log()).filter((entry) => entry.identity?.device_ref === original)).toEqual(joined);
  await second.call("devices.revoke", { id: chosen.id }, ws);
  const replacement = await pair(second, ws, "Lee at the bench");
  const next = (await devices()).find((device) => device.id === replacement.id)?.history_ref;
  expect(next).toBeTruthy();
  expect(next).not.toBe(original);
  const entries = await log();
  expect(
    entries.filter((entry) => entry.identity?.device_ref === original).map((entry) => entry.device),
  ).toEqual(["Lee at the bench", "Lee"]);
  expect(entries.filter((entry) => entry.identity?.device_ref === next)).toMatchObject([
    { kind: "joined", device: "Lee at the bench" },
  ]);
  expect((await read()).authors.filter((author) => author.ended)).toHaveLength(1);
  expect((await tasks()).some((task) => task.responsibility?.person_key === replacement.person.key)).toBe(
    false,
  );

  // After matching, renaming and replacing a teammate, each post still
  // belongs to the earlier writer, both on screen and in the saved copy.
  await page.goto(second.url + "/chat/" + chat.id);
  for (const [index, title] of ["Red proof", "Blue proof"].entries()) {
    const post = page.getByRole("article").filter({ hasText: title + " ready" });
    await expect(post).toContainText(`Earlier writer ${index + 1} · Lee`);
  }
  await page.getByRole("button", { name: "More for this conversation" }).click();
  const download = page.waitForEvent("download");
  await page.getByRole("menuitem", { name: /Download conversation/ }).click();
  const copy = await readFile(await (await download).path(), "utf8");
  expect(copy).toMatch(/## Earlier writer 1 · Lee .*?\n+~~~\nRed proof ready/);
  expect(copy).toMatch(/## Earlier writer 2 · Lee .*?\n+~~~\nBlue proof ready/);
  expect(copy).not.toMatch(/author_|dev_|Lee at the bench/);
  await setLanguage("hi");
  await expect(page.getByText("पहले लिखने वाले 1 · Lee", { exact: true })).toBeVisible();
  await expect(page.getByText("पहले लिखने वाले 2 · Lee", { exact: true })).toBeVisible();
});
