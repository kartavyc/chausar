import type {
  Agent,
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
    return { person: people.find((p) => p.mine)!, id: ok.device_id };
  }
  await pair(second, elsewhere, "Delivery only");
  for (const title of ["Red proof", "Blue proof"]) {
    const { person, id } = await pair(fresh, ws, "Lee", title === "Red proof" ? {} : undefined);
    if (title === "Red proof") {
      const linked = await pair(fresh, ws, "Lee", { sponsor: id });
      expect(linked.person.key).toBe(person.key);
    }
    await fresh.call(
      "tasks.create_for_person",
      { task: { title }, person: { name: person.name, key: person.key } },
      ws,
    );
  }
  const bot = (await fresh.call("agents.create", { name: "Stock clerk", wait_for_ai: true }, ws)) as Agent;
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
  expect((await read()).authors).toHaveLength(2);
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
  await pair(second, ws, "Lee");
  const chosen = await pair(second, ws, "Lee");
  await second.open(page, "/settings/data", ws);
  await expect(red).toContainText("Saved for later.");
  await expect(red).toContainText("Several teammates have this name.");
  const select = red.getByRole("combobox");
  await expect(select).toHaveValue("");
  await expect(select.locator("option")).toHaveCount(3);
  await select.selectOption(chosen.person.key);
  await second.call("devices.rename", { id: chosen.id, name: "Lee at the bench" }, ws);
  const match = red.getByRole("button", { name: "Match and assign listed tasks" });
  await match.click();
  await expect(region).toContainText("The team or the work changed.");
  await expect(select).toHaveValue("");
  const tasks = () => second.call("tasks.list", {}, ws) as Promise<Task[]>;
  expect((await tasks()).some((t) => t.responsibility)).toBe(false);
  await select.selectOption(chosen.person.key);
  await match.click();
  await expect(region).toContainText("Matched with Lee at the bench");
  await page.reload();
  await expect(region).toContainText("Matched with Lee at the bench");
  await expect(region).toContainText("Tasks assigned during this move · 1");
  const blue = region.locator("fieldset").filter({ hasText: "Blue proof" });
  await expect(blue.getByRole("combobox").locator("option")).toHaveCount(2);
  await expect(blue.locator("option").filter({ hasText: "Lee at the bench" })).toHaveCount(0);
  const work = await tasks();
  expect(work).toHaveLength(2);
  expect(work.find((t) => t.title === "Red proof")?.responsibility?.person_key).toBe(chosen.person.key);
  expect(work.find((t) => t.title === "Blue proof")?.responsibility).toBeFalsy();
  expect(((await second.call("workspaces.list")) as Workspace[]).filter((w) => w.id === ws)).toHaveLength(1);
  expect(await second.call("runs.list", {}, ws)).toEqual([]);
  await page.setViewportSize({ width: 360, height: 780 });
  await page.evaluate(() =>
    localStorage.setItem(
      "chausar.prefs",
      JSON.stringify({ ...JSON.parse(localStorage.getItem("chausar.prefs") ?? "{}"), language: "hi" }),
    ),
  );
  await page.reload();
  const hindi = page.getByRole("region", { name: "Print bench को यहाँ लाने के बाद टीम जाँचें" });
  await expect(hindi).toContainText("रुके हुए नियमित काम · Thursday count");
  await expect(hindi).toContainText("से मिलान हुआ");
  expect(await hindi.evaluate((el) => el.scrollWidth - el.clientWidth)).toBeLessThanOrEqual(1);
});
