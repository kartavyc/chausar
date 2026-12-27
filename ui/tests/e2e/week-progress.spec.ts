import { testPort } from "./loopback";
import type { Page } from "@playwright/test";
import type { Pairing, PlanWeek } from "../../src/contracts";
import { research, turns, words } from "./earning";
import { pastTheEdge, story } from "./earning-story";
import { type Stage, expect, test } from "./fixtures";
import { caller } from "./seed";

const goal = "Owners written to";
const log = (page: Page) => page.getByRole("button", { name: "Log progress for " + goal });
const dialog = (page: Page) => page.getByRole("dialog", { name: "Log progress" });
async function pair(app: Stage, ws: string, role: "member" | "viewer") {
  const { code } = (await app.call("devices.pair_start", {
    name: "Counter",
    role,
    workspaces: [ws],
  })) as Pairing;
  const response = await fetch(app.url + "/api/pair", {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ code, name: "Counter" }),
  });
  const { ok } = (await response.json()) as { ok: { token: string } };
  return { call: caller(app.url, ok.token), token: ok.token };
}

test("owner and teammate log real weekly work, correct it and catch stale forms", async ({
  app,
  page,
  browser,
}, info) => {
  test.setTimeout(120000);
  const pages = await research(testPort(70 + info.workerIndex));
  const before = app.ai.turns;
  const ws = await app.workspace("Local hiring progress");
  app.ai.turns = [...before, ...turns("en", pages.url)];
  let id: string;
  try {
    await app.open(page, "/", ws);
    id = await story(page, app, { ws, language: "en" }, async () => {});
  } finally {
    app.ai.turns = before;
    await pages.stop();
  }
  const other = await app.workspace("Private room for counter");
  const privateFile = (await app.call(
    "files.write",
    { path: "Private.txt", text: "Outside this plan" },
    other,
  )) as { id: string };
  const week = async () => (await app.call("plans.week", { id }, ws)) as PlanWeek;
  const input = { id, goal, number: 1 };
  const member = await pair(app, ws, "member");
  const viewer = await pair(app, ws, "viewer");
  await expect(viewer.call("plans.progress", input, ws)).rejects.toThrow();
  await expect(member.call("plans.week", { id }, other)).rejects.toThrow();
  await expect(member.call("plans.progress", input, ws)).rejects.toThrow();
  await expect(
    member.call("plans.progress", { ...input, evidence: { kind: "file", id: privateFile.id } }, ws),
  ).rejects.toThrow();
  await log(page).click();
  const form = dialog(page);
  await form.getByLabel("Quantity").fill("2");
  await form.getByLabel("Note").fill("Two visits");
  await form.getByRole("button", { name: "Save progress" }).click();
  await expect(page.getByText("Progress log (1)")).toBeVisible();
  await log(page).click();
  await form.getByRole("radio", { name: "Subtract" }).click();
  await form.getByLabel("Quantity").fill("3");
  await expect(form.getByRole("button", { name: "Save correction" })).toBeDisabled();
  await form.getByLabel("Quantity").fill("1");
  await form.getByRole("button", { name: "Save correction" }).click();
  await expect(page.getByText("Progress log (2)")).toBeVisible();
  await log(page).click();

  const peer = await browser.newPage({ viewport: { width: 390, height: 844 } });
  try {
    await peer.goto(app.url + "/#token=" + member.token);
    await peer.goto(app.url + "/plans/" + id);
    await log(peer).click();
    const pick = dialog(peer);
    await expect(pick.getByRole("radio", { name: "Subtract" })).toHaveCount(0);
    await expect(pick.getByRole("button", { name: "Save progress" })).toBeDisabled();
    await pick.getByRole("combobox", { name: "Link to this entry" }).click();
    await peer.getByRole("option", { name: new RegExp(words.en.first) }).click();
    await pick.getByLabel("Note").fill("One verified firm");
    await peer.screenshot({ path: info.outputPath("member-week.png") });
    expect(await pastTheEdge(peer)).toEqual([]);
    await pick.getByRole("button", { name: "Save progress" }).click();
    await expect(pick).toHaveCount(0);
    const snapshot = (await member.call("plans.week", { id }, ws)) as PlanWeek;
    const g = snapshot.goals[0]!;
    expect(g.done).toEqual(2);
    expect(g.notes[2]).toMatchObject({ note: "One verified firm", by: "person", evidence: { kind: "task" } });
    await expect(
      member.call("plans.progress", { ...input, evidence: g.notes[2]!.evidence }, ws),
    ).rejects.toThrow();
    await expect(
      member.call("plans.progress", { ...input, number: -1, evidence: g.notes[2]!.evidence }, ws),
    ).rejects.toThrow();
  } finally {
    await peer.close();
  }
  await expect(form.getByRole("alert")).toContainText("changed");
  await expect(form.getByRole("button", { name: "Save progress" })).toBeDisabled();
  await page.keyboard.press("Escape");
  await app.call("files.write", { path: "Proof.txt", text: "A confirmed visit" }, ws);
  const draft = (await app.call("files.write", { path: "Draft.txt", text: "Unfinished" }, ws)) as {
    id: string;
  };
  await app.call("files.mark", { id: draft.id, draft: true }, ws);
  await log(page).click();
  const choose = async (name: string) => {
    await form.getByRole("combobox", { name: "Evidence" }).click();
    await page.getByRole("option", { name, exact: true }).click();
  };
  await choose("File");
  await form.getByRole("combobox", { name: "Link to this entry" }).click();
  await expect(page.getByRole("option", { name: /Draft.txt|Private.txt/ })).toHaveCount(0);
  await page.getByRole("option", { name: /Proof.txt/ }).click();
  await expect(form.getByText(/Version 1/)).toBeVisible();
  await app.call("files.write", { path: "Proof.txt", text: "Checked visit", expect_version: 1 }, ws);
  await expect(form.getByText("The chosen file changed or is unavailable. Choose again.")).toBeVisible();
  await expect(form.getByRole("button", { name: "Save progress" })).toBeDisabled();
  await form.getByRole("combobox", { name: "Link to this entry" }).click();
  await page.getByRole("option", { name: /Proof.txt/ }).click();
  await expect(form.getByText(/Version 2/)).toBeVisible();
  await form.getByRole("button", { name: "Save progress" }).click();
  await expect(page.getByText("Progress log (4)")).toBeVisible();
  await app.call("files.write", { path: "Proof.txt", text: "Changed after counting", expect_version: 2 }, ws);
  await app.call("objects.create", { type: "lead", fields: { name: "Saved firm" } }, ws);
  await log(page).click();
  await choose("Record");
  await form.getByRole("combobox", { name: "Record type" }).click();
  await page.getByRole("option", { name: "Leads", exact: true }).click();
  await form.getByRole("combobox", { name: "Link to this entry" }).click();
  await page.getByRole("option", { name: /Saved firm/ }).click();
  await expect(page.getByRole("option", { name: /Saved firm/ })).toHaveCount(0);
  await page.screenshot({ path: info.outputPath("owner-week.png"), animations: "disabled" });
  await form.getByRole("button", { name: "Save progress" }).click();
  await page.getByText("Progress log (5)").click();
  expect((await week()).goals[0]?.done).toEqual(4);
  await expect(page.getByText("One verified firm")).toBeVisible();
  await page.screenshot({ path: info.outputPath("weekly-history.png"), animations: "disabled" });
  await page.getByRole("button", { name: "Open file version 2" }).click();
  const pinned = page.getByRole("dialog", { name: "Proof.txt" });
  await expect(pinned).toContainText("Checked visit");
  await expect(pinned).not.toContainText("Changed after counting");
  await page.screenshot({ path: info.outputPath("counted-proof.png"), animations: "disabled" });
  await page.keyboard.press("Escape");
  await expect(pinned).toHaveCount(0);
  await expect(page.getByRole("button", { name: "Open task" })).toBeVisible();
  await page.getByRole("button", { name: "Open record" }).click();
  await expect(page.getByText("Saved firm").first()).toBeVisible();
});
