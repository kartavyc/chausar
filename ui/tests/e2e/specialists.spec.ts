import type { Page } from "@playwright/test";
import type { Agent } from "../../src/contracts";
import { expect, test } from "./fixtures";

const example = "Review fictional vase quotes";
const history = (n: number) => ({
  name: "studio-session.jsonl",
  mimeType: "application/json",
  buffer: Buffer.from(
    [
      ...Array.from({ length: n }, (_, i) => ({
        type: "user",
        message: { role: "user", content: example + " " + i },
        project: "Private directory",
      })),
      { type: "assistant", message: { role: "assistant", content: "Private reply" } },
    ]
      .map((x) => JSON.stringify(x))
      .join("\n"),
  ),
});
const button = (page: Page, name: string) => page.getByRole("button", { name, exact: true });
async function choose(page: Page, n: number, label = "Choose history file") {
  const picker = page.waitForEvent("filechooser");
  await button(page, label).press("Enter");
  await (await picker).setFiles(history(n));
}

test("a new owner can skip or edit a template entirely by keyboard, with no AI", async ({ page, fresh }) => {
  const ws = await fresh.workspace("Lark");
  fresh.ai.asked = [];
  const agents = async () => ((await fresh.call("agents.list", {}, ws)) as Agent[]).filter((a) => !a.lead);
  await fresh.open(page, "/", ws);
  const launch = button(page, "Choose a specialist");
  await launch.press("Enter");
  await button(page, "Reply writer").press("Enter");
  const name = page.getByRole("textbox", { name: "Name", exact: true });
  await name.press("Enter");
  await button(page, "Skip").press("Enter");
  await expect(launch).toBeFocused();
  expect(await agents()).toEqual([]);
  await launch.press("Enter");
  await button(page, "Preview recent requests").press("Enter");
  await choose(page, 2);
  await expect(page.getByText(/We need 5/)).toBeVisible();
  await choose(page, 7);
  await expect(page.getByText(/No connected AI/)).toBeVisible();
  await button(page, "Use templates instead").press("Enter");
  await button(page, "Work planner").press("Enter");
  await name.fill("Morning planner");
  await name.press("Tab");
  await expect(page.getByRole("textbox", { name: "Job" })).toBeFocused();
  expect(await agents()).toEqual([]);
  await button(page, "Create specialist").press("Enter");
  await expect.poll(agents).toHaveLength(1);
  expect((await agents())[0]).toMatchObject({
    name: "Morning planner",
    autonomy: "suggest",
    skills: ["@none"],
    tools: ["view.show"],
    network: false,
  });
  expect(fresh.ai.asked).toEqual([]);
  expect(await fresh.call("runs.list", {}, ws)).toEqual([]);
});

test("examples remain on the device until reviewed consent and never create a specialist", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Orchard");
  app.ai.asked = [];
  const idea = {
    name: "Quote reviewer",
    role: "Compares offers",
    instructions: "Highlight gaps in the quotes.",
  };
  app.ai.turns = [
    {
      when: example,
      steps: [() => ({ text: JSON.stringify({ specialists: [{ ...idea, tools: ["*"] }, idea] }) })],
    },
  ];
  const calls: string[] = [];
  page.on("websocket", (socket) => socket.on("framesent", (frame) => calls.push(String(frame.payload))));
  page.on("request", (r) => calls.push(r.postData() ?? ""));
  await app.open(page, "/agents", ws);
  const agents = async () => ((await app.call("agents.list", {}, ws)) as Agent[]).filter((a) => !a.lead);
  await button(page, "Choose a specialist").click();
  await button(page, "Preview recent requests").click();
  await choose(page, 6);
  await expect(page.getByText(example + " 5")).toBeVisible();
  await expect(page.getByText("Private reply")).toHaveCount(0);
  await page.getByRole("combobox", { name: "AI for these suggestions" }).click();
  await page
    .getByRole("option", { name: /OpenAI/ })
    .first()
    .click();
  const consent = page.getByRole("checkbox", { name: /I agree to share/ });
  const send = button(page, "Send and suggest");
  await expect(send).toBeDisabled();
  await consent.check();
  await button(page, "Remove request 1").click();
  await expect(consent).not.toBeChecked();
  await expect(send).toBeDisabled();
  await consent.check();
  expect(app.ai.asked).toEqual([]);
  expect(calls.join("")).not.toContain(example);
  expect(await page.evaluate(() => JSON.stringify([localStorage, sessionStorage]))).not.toContain(example);
  await send.click();
  await expect(button(page, idea.name)).toBeVisible();
  await expect(page.getByText("Template", { exact: true }).filter({ visible: true })).toHaveCount(2);
  expect(app.ai.asked).toHaveLength(1);
  const [body] = app.ai.asked as { tools?: unknown[] }[];
  expect(body?.tools ?? []).toEqual([]);
  expect(JSON.stringify(body)).toContain(example + " 4");
  for (const value of [example + " 5", "Private reply", "Private directory", "studio-session.jsonl"])
    expect(calls.join("") + JSON.stringify(body)).not.toContain(value);
  expect(calls.filter((x) => x.includes(example))).toHaveLength(1);
  await button(page, idea.name).click();
  await expect(page.getByLabel("How it should work")).toHaveValue(idea.instructions);
  expect(await agents()).toEqual([]);
  await page.keyboard.press("Escape");
  await expect(page.getByRole("dialog")).toHaveCount(0);
  expect(await agents()).toEqual([]);
  expect(await app.call("runs.list", {}, ws)).toEqual([]);
  expect(await app.call("conversations.list", {}, ws)).toEqual([]);
  await button(page, "Choose a specialist").click();
  await button(page, "Preview recent requests").click();
  await expect(page.getByText(example + " 4")).toHaveCount(0);
  await expect(page.getByRole("checkbox", { name: /I agree/ })).toHaveCount(0);
  app.ai.turns = [{ when: example, steps: [() => ({ text: "Not a suggestion" })] }];
  await choose(page, 5);
  await page.getByRole("combobox", { name: "AI for these suggestions" }).click();
  await page
    .getByRole("option", { name: /OpenAI/ })
    .first()
    .click();
  await consent.check();
  await send.click();
  await expect(page.getByText(/No suggestions this time/)).toBeVisible();
  await expect(page.getByText("Template", { exact: true }).filter({ visible: true })).toHaveCount(3);
  expect(await agents()).toEqual([]);
});

test("only the edited AI suggestion reaches agents.create", async ({ app, page }) => {
  const ws = await app.workspace("Ceramic studio");
  const idea = { name: "Quote reviewer", role: "Compares offers", instructions: "Compare prices." };
  app.ai.turns = [{ when: example, steps: [() => ({ text: JSON.stringify({ specialists: [idea] }) })] }];
  const creates: unknown[] = [];
  page.on("websocket", (socket) =>
    socket.on("framesent", (frame) => {
      const sent = JSON.parse(String(frame.payload));
      if (sent.op === "agents.create") creates.push(sent.input);
    }),
  );
  await app.open(page, "/agents", ws);
  await button(page, "Choose a specialist").click();
  await button(page, "Preview recent requests").click();
  await choose(page, 5);
  const select = page.getByRole("combobox", { name: "AI for these suggestions" });
  await select.click();
  await page
    .getByRole("option", { name: /OpenAI/ })
    .first()
    .click();
  const consent = page.getByRole("checkbox", { name: /I agree/ });
  await consent.check();
  await choose(page, 6);
  await expect(page.getByText(example + " 5")).toBeVisible();
  await expect(consent).not.toBeChecked();
  await consent.check();
  await button(page, "Send and suggest").click();
  await button(page, idea.name).click();
  await page.getByLabel("How it should work").fill("Flag missing dates.");
  expect(creates).toEqual([]);
  await button(page, "Create specialist").click();
  await expect(page.getByRole("dialog")).toHaveCount(0);
  expect(creates).toEqual([
    {
      ...idea,
      instructions: "Flag missing dates.",
      autonomy: "suggest",
      skills: ["@none"],
      tools: ["view.show"],
      network: false,
      plan_first: true,
    },
  ]);
  const saved = (await app.call("agents.list", {}, ws)) as Agent[];
  expect(saved.filter((a) => !a.lead)).toMatchObject(creates);
  expect(JSON.stringify(saved)).not.toContain(example);
  expect(await app.call("runs.list", {}, ws)).toEqual([]);
});

test("the Hindi preview and review fit a narrow phone", async ({ fresh, page }) => {
  const ws = await fresh.workspace("कमल");
  await page.setViewportSize({ width: 320, height: 660 });
  await page.addInitScript(() => localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi" })));
  await fresh.open(page, "/", ws);
  const fits = async () => {
    const dialog = page.getByRole("dialog");
    await expect(dialog).toBeVisible();
    expect(
      await dialog.evaluate((el) =>
        Math.max(...[el, ...el.children].map((x) => x.scrollWidth - x.clientWidth)),
      ),
    ).toBeLessThanOrEqual(1);
  };
  await button(page, "विशेषज्ञ चुनें").click();
  await fits();
  await button(page, "हाल के अनुरोध देखें").click();
  await choose(page, 6, "इतिहास की फ़ाइल चुनें");
  await expect(page.getByText(/इस डिवाइस पर 6 अनुरोध/)).toBeVisible();
  await fits();
  await button(page, "टेम्पलेट इस्तेमाल करें").click();
  await button(page, "जवाब लेखक").click();
  await expect(button(page, "विशेषज्ञ बनाएँ")).toBeVisible();
  await fits();
  await button(page, "छोड़ें").click();
  await expect(page.getByRole("dialog")).toHaveCount(0);
});
