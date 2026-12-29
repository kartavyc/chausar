/**
 * Waiting for a routine from desktop chat: a person's own wait, an agent's wait that goes on after a
 * restart, and who may do it. Fictional records, the real engine and a stand-in AI on this computer.
 */
import type { Page } from "@playwright/test";
import type { Conversation, Message, Routine, RoutineLog, Run } from "../../src/contracts";
import { KEYS, expect, test, type Stage } from "./fixtures";
import { caller } from "./seed";

const CLOSED = "This question is closed. Send a new message if it still matters.";
const count = "Count the seedlings in the greenhouse";

async function chat(s: Stage, ws: string, title: string) {
  return (await s.call("conversations.create", { title }, ws)) as Conversation;
}
async function save(s: Stage, ws: string, reports: string) {
  return (await s.call(
    "routines.save",
    { title: "Count seedlings", schedule: { every: "1d" }, do: { prompt: count, conversation_id: reports } },
    ws,
  )) as Routine;
}
const said = async (s: Stage, ws: string, id: string) =>
  ((await s.call("messages.list", { conversation_id: id }, ws)) as Message[])
    .flatMap((m) => m.parts)
    .flatMap((p) => (p.type === "text" ? [p.text] : []));
const runs = async (s: Stage, ws: string, id: string) =>
  (await s.call("runs.list", { conversation_id: id }, ws)) as Run[];
const card = (page: Page) => page.getByRole("region", { name: "Count seedlings", exact: true });
const state = (page: Page) => card(page).getByRole("status");

async function choose(page: Page) {
  await page.getByRole("button", { name: "More for this conversation" }).click();
  await page.getByRole("menuitem", { name: /^Wait for a routine/ }).click();
  const dialog = page.getByRole("dialog", { name: "Wait for a routine" });
  await dialog.getByRole("button", { name: "Count seedlings", exact: true }).click();
  await expect(dialog).toHaveCount(0);
}
async function restart(s: Stage, page: Page) {
  await s.kill();
  await s.restart();
  await page.reload();
}

for (const language of ["en", "hi"] as const) {
  test(`a private routine prompt has no answer in chat or history (${language})`, async ({ page, fresh }) => {
    await page.setViewportSize({ width: 1280, height: 800 });
    await fresh.call("providers.connect", { id: "openai", key: KEYS.good });
    const ws = await fresh.workspace("Greenhouse");
    const reports = await chat(fresh, ws, "Morning reports");
    const routine = await save(fresh, ws, reports.id);
    const privateQuestion =
      language === "hi" ? "कृपया अपना लॉगिन कोड बताइए।" : "Fictional private question label";
    fresh.ai.turns.push({
      when: count,
      steps: [
        () => ({
          tool: {
            name: "messages.ask",
            input: { question: privateQuestion, ...(language === "en" && { sensitive: true }) },
          },
        }),
        () => ({ text: "Six seedlings." }),
      ],
    });
    await page.addInitScript((language) => {
      localStorage.setItem("chausar.prefs", JSON.stringify({ language }));
    }, language);
    const path = "/chat/" + reports.id;
    await fresh.open(page, path, ws);
    await fresh.call("routines.run_now", { id: routine.id }, ws);
    const notice =
      language === "hi"
        ? "इस अनुरोध के लिए निजी जानकारी चाहिए। साइन-इन पेज या कनेक्शन की सेटिंग इस्तेमाल करें। निजी जानकारी चैट में न डालें।"
        : "This request needs private input. Use the sign-in page or connection settings. Keep private information out of chat.";
    const answer = language === "hi" ? "आपका जवाब" : "Your answer";
    const log = page.getByRole("log");
    const checkChat = async () => {
      await expect(log.getByText(notice, { exact: true })).toBeVisible();
      await expect(log.getByText(privateQuestion)).toHaveCount(0);
      await expect(log.getByRole("textbox")).toHaveCount(0);
      await expect(page.getByRole("textbox", { name: answer })).toHaveCount(0);
    };
    await checkChat();
    await expect.poll(() => runs(fresh, ws, reports.id)).toMatchObject([{ state: "done", waiting: [] }]);
    await restart(fresh, page);
    await checkChat();

    await page.goto(`${fresh.url}/routines?open=${routine.id}`);
    const history = page.getByRole("list", { name: language === "hi" ? "इतिहास" : "History" });
    await expect(history.getByText(notice, { exact: true })).toBeVisible();
    await expect(history.getByText("Six seedlings.")).toBeVisible();
    await expect(history.getByText(privateQuestion)).toHaveCount(0);
    await expect(history.getByRole("textbox")).toHaveCount(0);
    const rows = (await fresh.call("routines.history", { id: routine.id }, ws)) as RoutineLog[];
    expect(rows[0]?.outcome).toBe("done");
    expect(rows[0]?.note).toBe("Six seedlings.");
    expect(JSON.stringify(rows)).not.toContain(privateQuestion);
  });
}

test("a person waits for a routine in a chat and follows it through a restart", async ({
  page,
  fresh,
}, info) => {
  await page.setViewportSize({ width: 1280, height: 800 });
  await fresh.call("providers.connect", { id: "openai", key: KEYS.good });
  const ws = await fresh.workspace("Greenhouse");
  const reports = await chat(fresh, ws, "Morning reports");
  const routine = await save(fresh, ws, reports.id);
  const planting = await chat(fresh, ws, "Planting plan");
  fresh.ai.turns.push(
    {
      when: count,
      steps: [
        () => ({ tool: { name: "messages.ask", input: { question: "Count the far bed too?" } } }),
        () => ({ text: "Waiting for your answer." }),
      ],
    },
    { when: "The owner answers", steps: [() => ({ text: "Six seedlings." })] },
  );
  fresh.ai.asked = [];
  await fresh.open(page, "/chat/" + planting.id, ws);

  await choose(page);
  await expect(state(page)).toHaveText("Not started yet");
  // Looking on only: no work, no AI, and the routine is as it was.
  expect(await runs(fresh, ws, planting.id)).toEqual([]);
  expect(fresh.ai.asked).toEqual([]);
  const before = (await fresh.call("routines.get", { id: routine.id }, ws)) as Routine;
  expect(before.next_at).toBe(routine.next_at);
  expect(await fresh.call("routines.list", {}, ws)).toHaveLength(1);

  await choose(page);
  await expect(
    page.getByText("This chat is already waiting for that routine.", { exact: true }),
  ).toBeVisible();
  await expect(card(page)).toHaveCount(1);

  await fresh.call("routines.run_now", { id: routine.id }, ws);
  // A workflow also waits while its agent is still working. Crash only once the
  // question has been persisted and the provider has finished its turn.
  await expect.poll(() => runs(fresh, ws, reports.id)).toMatchObject([{ state: "waiting" }]);
  await expect(state(page)).toHaveText("Waiting");
  await restart(fresh, page);
  await expect(state(page)).toHaveText("Waiting");
  await expect(card(page)).toHaveCount(1);

  await card(page).getByRole("button", { name: "Open" }).click();
  const panel = page.getByRole("complementary", { name: "Details" });
  await expect(panel).toContainText("Count seedlings");
  await page.getByRole("button", { name: "Close panel" }).click();

  // The routine asks in the chat it reports to, and the waiting chat only shows where it stands.
  await page.goto(`${fresh.url}/chat/${reports.id}`);
  await page.getByRole("textbox", { name: "Your answer" }).fill("Yes");
  await page.getByRole("button", { name: "Answer", exact: true }).click();
  await expect.poll(() => said(fresh, ws, reports.id)).toContain("Six seedlings.");
  await page.goto(`${fresh.url}/chat/${planting.id}`);
  await expect(state(page)).toHaveText("Done");
  await expect(card(page)).toContainText("Six seedlings.");
  await page.screenshot({ path: info.outputPath("person-wait.png") });
  expect(await said(fresh, ws, planting.id)).not.toContain("Six seedlings.");
  expect(await runs(fresh, ws, planting.id)).toEqual([]);

  await restart(fresh, page);
  await expect(state(page)).toHaveText("Done");
  await expect(card(page)).toHaveCount(1);
});

test("an agent's wait goes on after a restart, and a question nobody waits for stays closed", async ({
  page,
  fresh,
}, info) => {
  await page.setViewportSize({ width: 1280, height: 800 });
  await fresh.call("providers.connect", { id: "openai", key: KEYS.good });
  const ws = await fresh.workspace("Orchard");
  const reports = await chat(fresh, ws, "Morning reports");
  const routine = await save(fresh, ws, reports.id);
  const planting = await chat(fresh, ws, "Planting plan");
  const herbs = await chat(fresh, ws, "Herb beds");
  fresh.ai.turns.push(
    {
      when: "Plan the beds after the count",
      steps: [
        () => ({ tool: { name: "runs.wait", input: { what: "the count", routine_id: routine.id } } }),
        () => ({ text: "I will carry on once it has run." }),
      ],
    },
    {
      when: "Plan the herb beds",
      steps: [
        () => ({ tool: { name: "messages.ask", input: { question: "Which herb bed first?" } } }),
        () => ({ text: "Waiting for your answer." }),
      ],
    },
    { when: "Never mind, start with the mint", steps: [() => ({ text: "Starting with the mint." })] },
    { when: count, steps: [() => ({ text: "Six seedlings." })] },
    { when: "The routine you were waiting for has run", steps: [() => ({ text: "Planned for six." })] },
  );
  const composer = page.getByRole("textbox", { name: "Message Chausar", exact: true });
  await fresh.open(page, "/chat/" + planting.id, ws);
  await composer.fill("Plan the beds after the count");
  await composer.press("Enter");
  await expect(state(page)).toHaveText("Not started yet");
  await expect(page.getByRole("log").getByText("I will carry on once it has run.")).toBeVisible();

  await page.goto(`${fresh.url}/chat/${herbs.id}`);
  await composer.fill("Plan the herb beds");
  await composer.press("Enter");
  await expect(page.getByRole("log").getByText("Waiting for your answer.")).toBeVisible();
  await composer.fill("Never mind, start with the mint");
  await composer.press("Enter");
  await expect(page.getByRole("log").getByText("Starting with the mint.")).toBeVisible();
  await expect(page.getByText(CLOSED)).toBeVisible();

  await restart(fresh, page);
  await expect(page.getByText(CLOSED)).toBeVisible();
  await expect(page.getByRole("textbox", { name: "Your answer" })).toHaveCount(0);
  expect((await runs(fresh, ws, planting.id)).map((r) => r.state)).toEqual(["waiting"]);

  await page.goto(`${fresh.url}/chat/${planting.id}`);
  await expect(state(page)).toHaveText("Not started yet");
  await fresh.call("routines.run_now", { id: routine.id }, ws);
  await expect(state(page)).toHaveText("Done", { timeout: 15_000 });
  await expect(card(page)).toContainText("Six seedlings.");
  await expect(page.getByRole("log").getByText("Planned for six.")).toBeVisible();
  await expect(card(page)).toHaveCount(1);
  await page.screenshot({ path: info.outputPath("agent-wait.png") });
  expect((await runs(fresh, ws, planting.id)).map((r) => r.state)).toEqual(["done"]);
});

test("waiting follows the person's role and the chat's workspace", async ({ browser, app }) => {
  const ws = await app.workspace("Nursery");
  const other = await app.workspace("Another nursery");
  const planting = await chat(app, ws, "Planting plan");
  const away = await chat(app, ws, "Put away");
  await app.call("conversations.archive", { id: away.id }, ws);
  const routine = await save(app, ws, (await chat(app, ws, "Morning reports")).id);
  const theirs = await save(app, other, (await chat(app, other, "Morning reports")).id);
  const pair = async (role: "member" | "viewer") => {
    const p = (await app.call("devices.pair_start", { name: role, role, workspaces: [ws] })) as {
      code: string;
    };
    const r = await fetch(`${app.url}/api/pair`, {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ code: p.code, name: role }),
    });
    return ((await r.json()) as { ok: { token: string } }).ok.token;
  };
  const open = async (token: string) => {
    const page = await browser.newPage();
    await page.addInitScript(
      ([host, id]) => localStorage.setItem("chausar.workspace", JSON.stringify({ [host]: id })),
      [new URL(app.url).host, ws] as const,
    );
    await page.goto(`${app.url}/#token=${token}`);
    await expect(page.locator("main").first()).toBeVisible();
    await page.goto(`${app.url}/chat/${planting.id}`);
    return page;
  };
  const input = { conversation_id: planting.id, routine_id: routine.id };

  const member = await pair("member");
  const writing = await open(member);
  await choose(writing);
  await expect(state(writing)).toHaveText("Not started yet");

  const viewer = await pair("viewer");
  const looking = await open(viewer);
  await expect(state(looking)).toHaveText("Not started yet");
  await expect(looking.getByRole("button", { name: "Copy chat link", exact: true })).toBeVisible();
  await expect(looking.getByRole("button", { name: "More for this conversation" })).toHaveCount(0);
  await expect(caller(app.url, viewer)("conversations.wait_for_routine", input, ws)).rejects.toThrow();

  const asMember = caller(app.url, member);
  await expect(
    asMember("conversations.wait_for_routine", { ...input, routine_id: theirs.id }, ws),
  ).rejects.toThrow();
  await expect(asMember("conversations.wait_for_routine", input, other)).rejects.toThrow();
  await expect(
    asMember("conversations.wait_for_routine", { ...input, conversation_id: away.id }, ws),
  ).rejects.toThrow("Choose an open chat to wait in.");
  await writing.close();
  await looking.close();
});
