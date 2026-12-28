import type { DeviceTeam, Task, TaskPage, TaskPerson, Pairing, NoticesNow } from "../../src/contracts";
import { test, expect, type Stage, KEYS } from "./fixtures";
import { caller } from "./seed";

async function pair(app: Stage, team: DeviceTeam, first: boolean, additional_device_for?: string) {
  const { code } = (await app.call("devices.pair_start", {
    name: first ? team.first_name : team.second_name,
    team_id: team.id,
    role: "member",
    additional_device_for,
    workspaces: [team.shared_id, first ? team.first_id : team.second_id],
  })) as Pairing;
  const result = await fetch(app.url + "/api/pair", {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ code }),
  });
  const { ok } = (await result.json()) as { ok: { token: string; device_id: string } };
  return { ...ok, call: caller(app.url, ok.token) };
}
async function setup(fresh: Stage) {
  await fresh.call("providers.connect", { id: "openai", key: KEYS.good });
  const original = await fresh.workspace("Not shared");
  const team = (await fresh.call(
    "devices.team_create",
    {
      id: "teams-project",
      shared: { name: "Placements" },
      first: { name: "Asha's desk" },
      second: { name: "Ravi's desk" },
      first_name: "Asha",
      second_name: "Ravi",
    },
    original,
  )) as DeviceTeam;
  const a = await pair(fresh, team, true),
    b = await pair(fresh, team, false);
  return { team, a, b, ws: team.shared_id };
}

test("assign to a person on Home, keep private rooms separate and hand off without running AI", async ({
  fresh,
  browser,
  page,
}, info) => {
  const { team, a, b, ws } = await setup(fresh);
  await fresh.call("tasks.create", { title: "Personal application notes" }, team.first_id);
  await fresh.open(page, "/work", ws);
  await page.getByRole("button", { name: "New task", exact: true }).click();
  const add = page.getByRole("dialog", { name: "New task" });
  await add.getByLabel("What needs doing").fill("Confirm Friday with the candidate");
  await add.getByRole("combobox", { name: "Person responsible" }).click();
  await page.getByRole("option", { name: "Asha" }).click();
  await add.getByRole("button", { name: "Add", exact: true }).click();
  await expect(add).toHaveCount(0);
  await expect(page.getByRole("combobox", { name: "Person responsible" })).toContainText("Asha");
  const [task] = (await fresh.call("tasks.list", {}, ws)) as Task[];
  expect(task).toMatchObject({ agent_id: null, state: "todo", attempts: 0 });
  const mine = async (person: typeof a) =>
    ((await person.call("tasks.board", { focus: "mine" }, ws)) as TaskPage).tasks;
  expect((await mine(a)).map((t) => t.id)).toEqual([task!.id]);
  expect(await mine(b)).toEqual([]);
  expect(JSON.stringify(await b.call("tasks.people", {}, ws))).not.toContain(team.first_id);
  await expect(b.call("tasks.get", { id: task!.id }, team.first_id)).rejects.toThrow();
  const notices = (await a.call("notices.list", {}, ws)) as NoticesNow;
  const alert = notices.list.find((n) => n.kind === "assigned")!;
  expect(alert.path).toBe(`/work?focus=mine&assigned_space=${ws}`);
  expect(JSON.stringify(alert)).not.toContain(task!.title);
  const ash = await browser.newPage({ viewport: { width: 390, height: 844 } });
  await ash.addInitScript(
    ([host, id]) => localStorage.setItem("chausar.workspace", JSON.stringify({ [host]: id })),
    [new URL(fresh.url).host, team.first_id] as const,
  );
  await ash.goto(fresh.url + "/#token=" + a.token);
  await ash.goto(fresh.url + alert.path);
  const status = ash.getByRole("combobox", { name: "Work filter" });
  await expect(status).toContainText("Mine");
  await expect(ash.getByText(task!.title, { exact: true })).toBeVisible();
  await expect(ash.getByText("Personal application notes")).toHaveCount(0);
  await ash.goto(fresh.url + "/");
  await expect(ash.getByRole("heading", { name: "Assigned to you" })).toBeVisible();
  await ash.getByRole("link", { name: "See my tasks" }).click();
  await ash.getByText(task!.title, { exact: true }).click();
  const person = ash.getByRole("combobox", { name: "Person responsible" });
  await expect(person).toContainText("You");
  await person.click();
  await ash.getByRole("option", { name: "Ravi" }).click();
  await expect(ash.getByRole("listbox")).toHaveCount(0);
  await expect(ash.getByRole("combobox", { name: "AI agent" })).toContainText("Nobody yet");
  expect(await ash.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth)).toBeTruthy();
  await ash.screenshot({ path: info.outputPath("pass.png") });
  await ash.getByRole("button", { name: "Assign to Ravi" }).click();
  await expect.poll(() => mine(a)).toEqual([]);
  expect((await mine(b)).map((t) => t.id)).toEqual([task!.id]);
  await expect(page.getByRole("combobox", { name: "Person responsible" })).toContainText("Ravi");
  await page.screenshot({ path: info.outputPath("owner.png") });
  await page.getByRole("combobox", { name: "Person responsible" }).click();
  await page.getByRole("option", { name: "Nobody yet" }).click();
  await page.getByRole("button", { name: "Remove assignment" }).click();
  await expect.poll(() => mine(b)).toEqual([]);
  expect(await fresh.call("tasks.get", { id: task!.id }, ws)).toMatchObject({
    agent_id: null,
    state: "todo",
    attempts: 0,
  });
  await ash.close();
});

test("a confirmed second device follows a member while a future replacement cannot inherit their tasks", async ({
  fresh,
}) => {
  const { team, a, ws } = await setup(fresh);
  const self = ((await a.call("tasks.people", {}, ws)) as TaskPerson[]).find((p) => p.mine)!;
  const title = "Review the opening";
  const create = { person: { key: self.key, name: self.name }, task: { title } };
  await fresh.call("tasks.create_for_person", create, ws);
  const second = await pair(fresh, team, true, a.device_id);
  const mine = async (person: typeof a) =>
    ((await person.call("tasks.board", { focus: "mine" }, ws)) as TaskPage).tasks;
  expect((await mine(second)).map((t) => t.title)).toEqual([title]);
  expect(
    ((await second.call("tasks.people", {}, ws)) as TaskPerson[]).filter((p) => p.name === self.name),
  ).toHaveLength(1);
  await fresh.call("devices.revoke", { id: a.device_id });
  expect((await mine(second)).map((t) => t.title)).toEqual([title]);
  await fresh.call("devices.revoke", { id: second.device_id });
  const replacement = await pair(fresh, team, true);
  expect(await mine(replacement)).toEqual([]);
  await expect(fresh.call("tasks.create_for_person", create, ws)).rejects.toThrow();
});
