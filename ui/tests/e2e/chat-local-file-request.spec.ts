import type { Agent, Conversation, Pairing } from "../../src/contracts";
import { expect, test } from "./fixtures";

const name = "sample.txt";
const contents = "One-time fictional reading 143";

test("a joined member can cancel, switch chats, decline and share a selected file once", async ({
  app,
  page,
}) => {
  test.setTimeout(60_000);
  const workspace = await app.workspace("Sample field station");
  const agent = (await app.call("agents.create", { name: "Sample analyst" }, workspace)) as Agent;
  const chat = (title: string) =>
    app.call("conversations.create", { title, agent_ids: [agent.id] }, workspace) as Promise<Conversation>;
  const [first, second] = await Promise.all([chat("Reading A"), chat("Reading B")]);
  const pairing = (await app.call("devices.pair_start", {
    name: "Sample laptop",
    role: "member",
    origin: app.url,
    workspaces: [workspace],
  })) as Pairing;
  app.ai.asked = [];
  app.ai.turns = ["Read the first sample", "Read the second sample"].map((when) => ({
    when,
    steps: [
      () => ({
        tool: { name: "messages.ask", input: { question: "Please share the sample.", file_name: name } },
      }),
      () => ({ text: "Waiting for the sample." }),
    ],
  }));
  app.ai.turns.push(
    { when: contents, steps: [() => ({ text: "Read the sample." })] },
    { when: "Local file request declined.", steps: [() => ({ text: "Continuing without the sample." })] },
  );
  await page.addInitScript((fileName) => {
    const read = File.prototype.arrayBuffer;
    File.prototype.arrayBuffer = function () {
      if (this.name === fileName) {
        sessionStorage.setItem("sample-reads", String(Number(sessionStorage.getItem("sample-reads")) + 1));
      }
      return read.call(this);
    };
  }, name);

  await page.goto(pairing.url!);
  await page.getByRole("button", { name: "Join server" }).click();
  await expect(page.getByRole("navigation", { name: "Main" })).toBeVisible();
  const chatPath = (c: Conversation) => `${app.url}/chat/${c.id}`;
  const choose = page.getByRole("button", { name: "Choose local file" });
  const dialog = page.getByRole("dialog", { name: "Share this file once?" });
  const shares = () =>
    (app.ai.asked ?? []).filter((request) => JSON.stringify(request.input).includes(contents));
  const reads = () => page.evaluate(() => Number(sessionStorage.getItem("sample-reads")));
  const pick = async () => {
    const picker = page.waitForEvent("filechooser");
    await choose.click();
    await (await picker).setFiles({ name, mimeType: "text/plain", buffer: Buffer.from(contents) });
    await expect(dialog).toBeVisible();
  };
  const send = async (c: Conversation, words: string) => {
    await page.goto(chatPath(c));
    const composer = page.getByRole("textbox", { name: "Message Sample analyst" });
    await composer.fill(words);
    await composer.press("Enter");
    await expect(choose).toBeVisible();
  };

  await send(first, "Read the first sample");
  await pick();
  for (const detail of [agent.name, "Reading A", "Sample field station", name, app.url]) {
    await expect(dialog).toContainText(detail);
  }
  await dialog.getByRole("button", { name: "Cancel", exact: true }).click();
  await expect(dialog).toHaveCount(0);
  expect(shares()).toHaveLength(0);
  expect(await reads()).toBe(0);

  await pick();
  // Keep the app mounted so the route change exercises the review's local selection lifetime.
  await page.evaluate((path) => {
    window.history.pushState({}, "", path);
    window.dispatchEvent(new PopStateEvent("popstate"));
  }, `/chat/${second.id}`);
  await expect(dialog).toHaveCount(0);
  await expect(page.getByRole("button", { name: "Share once" })).toHaveCount(0);
  expect(shares()).toHaveLength(0);
  expect(await reads()).toBe(0);

  await send(second, "Read the second sample");
  await page.getByRole("button", { name: "Decline request" }).click();
  await expect(page.getByText("Local file request declined.")).toBeVisible();
  expect(shares()).toHaveLength(0);

  await page.goto(chatPath(first));
  await expect(dialog).toHaveCount(0);
  await pick();
  await dialog.getByRole("button", { name: "Share once" }).click();
  await expect(page.getByText("Local file submitted once.")).toBeVisible();
  await expect.poll(() => shares().length).toBe(1);
  expect(await reads()).toBe(1);
  await page.reload();
  await expect(page.getByText("Local file submitted once.")).toBeVisible();
  await expect(choose).toHaveCount(0);
  expect(shares()).toHaveLength(1);
  await page.evaluate(() => localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi" })));
  await page.reload();
  await expect(page.getByText("स्थानीय फ़ाइल एक बार भेज दी गई है।")).toBeVisible();
});
