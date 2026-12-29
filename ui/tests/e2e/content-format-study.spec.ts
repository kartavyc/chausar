import { test, expect } from "./fixtures";

const header =
  "account,platform,series,post,date,hours,objective,count,delivery,hook,promise,sequence,proof,turn,response";
const row = (i: number, account = "sample-tailor") =>
  [
    account,
    "instagram",
    "Hindi hems",
    "ref-" + i,
    "2025-01-08",
    168,
    "views",
    10 * i,
    "organic",
    i > 30 ? "question" : "scene",
    "steps",
    "demo",
    "demonstration",
    "reveal",
    "book",
  ].join(",");
const csv = [header, ...Array.from({ length: 40 }, (_, i) => row(i + 1)), row(41, "other-shop")].join("\n");

test("compare within an account and save only an original one-change campaign", async ({
  fresh: app,
  page,
}, info) => {
  const ws = await app.workspace("Fictional tailor");
  const leaks: string[] = [];
  page.on("websocket", (socket) =>
    socket.on("framesent", ({ payload }) => {
      if (/sample-tailor|ref-40|other-shop/.test(String(payload))) leaks.push("research");
    }),
  );
  await app.open(page, "/", ws);
  await page.getByRole("button", { name: "Look around first" }).click();
  await page.getByRole("link", { name: "Content", exact: true }).click();
  const button = (name: string) => page.getByRole("button", { name, exact: true });
  const study = page.getByRole("dialog", { name: "Study post formats" });
  await button("Study post formats").click();
  await study.getByRole("radio", { name: "One post" }).press("ArrowRight");
  await study.getByLabel("Spreadsheet rows").fill(csv + "\n" + row(1));
  await button("Import posts").click();
  await expect(study.getByRole("alert")).toContainText("Nothing was added");
  await study
    .getByLabel("Open CSV or TSV")
    .setInputFiles({ name: "observations.csv", mimeType: "text/csv", buffer: Buffer.from(csv) });
  await expect(study.getByLabel("Spreadsheet rows")).toHaveValue(csv);
  await button("Import posts").click();
  await expect(study).toContainText("10 stronger · 10 typical");
  await expect(study).toContainText("Question appears in 10 of 10 stronger posts and 0 of 10 typical posts");
  await page.screenshot({ path: info.outputPath("comparison.png") });
  await button("Write my version").click();
  const fill = (name: string, value: string) => study.getByLabel(name, { exact: true }).fill(value);
  await study.getByRole("combobox", { name: "Your campaign channel" }).click();
  await page.getByRole("option", { name: "Instagram" }).click();
  await fill("Buyer outcome to measure", "Local fittings");
  await fill("Hook · Your opening line", "Book a fitting");
  await fill("Promise · What the buyer will learn", "Find the right length");
  await fill("Story sequence · Order of steps or scenes", "Try shoes then pin hem");
  await fill("Proof · Your own evidence or demonstration", "Film our fitting");
  await fill("Story turn · What changes the buyer’s mind", "The heel changes the length");
  await fill("Response · What to do next", "Pick a slot");
  await fill("Target, deadline and how to count a qualified buyer", "Five attended fittings within a week");
  await fill("B · New Hook", "Book a fitting");
  await study.getByRole("checkbox").click();
  await expect(button("Review in campaign")).toBeDisabled();
  await fill("B · New Hook", "Bringing heels?");
  await expect(study.getByRole("checkbox")).not.toBeChecked();
  await button("Back to comparison").click();
  const change = async (name: RegExp) => {
    await study.getByRole("combobox", { name: "Comparison group" }).click();
    await page.getByRole("option", { name }).click();
  };
  await change(/other-shop/);
  await expect(study).toContainText("0 stronger · 0 typical");
  await button("Write my version").click();
  await expect(study.getByLabel("Buyer outcome to measure")).toHaveValue("");
  await button("Back to comparison").click();
  await change(/sample-tailor/);
  await page.reload();
  await button("Study post formats").click();
  await button("Write my version").click();
  await expect(study.getByLabel("B · New Hook")).toHaveValue("Bringing heels?");
  await study.getByRole("checkbox").click();
  await button("Review in campaign").click();
  const campaign = page.getByRole("dialog", { name: "New campaign" });
  await expect(campaign.getByLabel("What it is for")).toHaveValue("Local fittings");
  await expect(campaign).toContainText(
    "Change only Hook. A uses “Book a fitting”. B uses “Bringing heels?”.",
  );
  await expect(app.call("content.projects", {}, ws)).resolves.toEqual([]);
  await campaign.getByLabel("Name", { exact: true }).fill("Hem test");
  await campaign.getByLabel("Who it is for").fill("Local customers");
  await button("Start the campaign").click();
  await expect(page).toHaveURL(/\/content\/projects\//);
  await expect(page.getByText(/Five attended fittings within a week/)).toBeVisible();
  expect(leaks).toEqual([]);
});

test("manual entry fits a narrow window in Hindi, persists only in its own workspace and can be cleared", async ({
  fresh: app,
  page,
}, info) => {
  const ws = await app.workspace("First shop");
  await app.workspace("Second shop");
  await app.open(page, "/", ws);
  await page.getByRole("button", { name: "Look around first" }).click();
  await page.getByRole("link", { name: "Content", exact: true }).click();
  const open = () => page.getByRole("button", { name: "Study post formats" }).click();
  await open();
  const study = page.getByRole("dialog");
  await study.getByLabel("Account handle").fill("demo-account");
  await study.getByLabel("Series name").fill("हिंदी वीडियो");
  await study.getByLabel("Post ID").fill("fixture1");
  await study.getByLabel("Posting date").fill("2025-01-08");
  for (const [label, value] of [
    ["Platform", "YouTube"],
    ["Distribution", "Ordinary organic post"],
    ["What you measured", "Bookings"],
    ["Hook", "Customer problem"],
  ] as const) {
    await study.getByRole("combobox", { name: label }).click();
    await page.getByRole("option", { name: value, exact: true }).click();
  }
  await study.getByLabel("Hours since posting").fill("48");
  await study.getByLabel("Count at that time").fill("0");
  await study.getByRole("button", { name: "Add post" }).click();
  await expect(study).toContainText("1 eligible");
  await study.getByRole("button", { name: "Write my version" }).click();
  await study.getByLabel("Buyer outcome to measure").fill("Bookings in a week");
  await study.getByRole("button", { name: "Back to comparison" }).click();
  await study.getByText("Review posts and exclusions (1)").click();
  await study.getByRole("button", { name: "Edit post fixture1" }).click();
  await study.getByLabel("Hours since posting").fill("24");
  await study.getByRole("button", { name: "Save changes" }).click();
  await page
    .getByRole("dialog", { name: "Move the last post to another group?" })
    .getByRole("button", { name: "Cancel" })
    .click();
  await study.getByRole("button", { name: "Cancel" }).click();
  await expect(study).toContainText("48 hours");
  await study.getByRole("button", { name: "Write my version" }).click();
  await expect(study.getByLabel("Buyer outcome to measure")).toHaveValue("Bookings in a week");
  await page.keyboard.press("Escape");
  const switchTo = async (name: string) => {
    await page.getByRole("button", { name: /^Workspace: / }).click();
    await page.getByRole("menuitemcheckbox", { name, exact: true }).click();
    await expect(page.getByRole("button", { name: "Workspace: " + name })).toBeVisible();
    await page.getByRole("link", { name: "Content", exact: true }).click();
    await expect(page.getByRole("button", { name: "Workspace: " + name })).toBeVisible();
  };
  await switchTo("Second shop");
  await open();
  await expect(study.getByLabel("Account handle")).toHaveValue("");
  await page.keyboard.press("Escape");
  await switchTo("First shop");
  await page.evaluate(() =>
    localStorage.setItem(
      "chausar.prefs",
      JSON.stringify({ ...JSON.parse(localStorage.getItem("chausar.prefs") ?? "{}"), language: "hi" }),
    ),
  );
  await page.setViewportSize({ width: 390, height: 844 });
  await page.reload();
  await page.getByRole("button", { name: "पोस्ट की बनावट समझें" }).click();
  await expect(study).toContainText("हिंदी वीडियो");
  await page.screenshot({ path: info.outputPath("comparison-hi.png") });
  expect(await study.evaluate((el) => el.scrollWidth <= el.clientWidth)).toBe(true);
  await study.getByRole("button", { name: "अध्ययन हटाएँ" }).click();
  await page
    .getByRole("dialog", { name: "इस टैब के सभी समूह और विवरण हटाएँ?" })
    .getByRole("button", { name: "अध्ययन हटाएँ" })
    .click();
  await expect(study.getByLabel("खाते का हैंडल")).toHaveValue("");
});

test("a viewer cannot open a study", async ({ fresh: app, page }) => {
  const ws = await app.workspace("Read only");
  const { code } = (await app.call("devices.pair_start", { role: "viewer", workspaces: [ws] })) as {
    code: string;
  };
  const response = await fetch(app.url + "/api/pair", {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ code }),
  });
  const { ok } = (await response.json()) as { ok: { token: string } };
  await page.goto(app.url + "/#token=" + ok.token);
  await expect(page.locator("main").first()).toBeVisible();
  await page.goto(app.url + "/content");
  await expect(page.getByRole("heading", { name: "Content", exact: true })).toBeVisible();
  await expect(page.getByRole("button", { name: "Study post formats" })).toHaveCount(0);
});
