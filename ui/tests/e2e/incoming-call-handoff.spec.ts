import type { Page } from "@playwright/test";
import type { Agent, ChatJobs, Conversation, IncomingCall, MessageSent, Pairing } from "../../src/contracts";
import { expect, test, type Stage } from "./fixtures";
import { syntheticSpeech } from "./synthetic-speech";

async function owner(app: Stage, page: Page, name: string) {
  const { code } = (await app.call("devices.pair_start", { role: "owner", every: true })) as Pairing;
  const response = await page.request.post(app.url + "/api/pair", { data: { code, name } });
  expect(response.ok()).toBe(true);
  const { ok } = (await response.json()) as { ok: { token: string; device_id: string } };
  const pickups: { id: string; send: () => void }[] = [];
  const speech = await syntheticSpeech(page, { onAnswer: (id, send) => pickups.push({ id, send }) });
  await page.goto(app.url + "/#token=" + ok.token);
  await expect(page.getByRole("main").first()).toBeVisible();
  return {
    page,
    id: ok.device_id,
    speech,
    pickups,
    ring: page.getByRole("complementary", { name: "Incoming agent call" }),
    dialog: page.getByRole("dialog", { name: "Voice mode" }),
  };
}

async function studio(app: Stage) {
  const ws = await app.workspace("Catalogue studio");
  const chat = (await app.call("conversations.create", { title: "Cover review" }, ws)) as Conversation;
  await app.call("voice.configure_incoming_calls", { enabled: true }, ws);
  await app.call(
    "permissions.save",
    {
      policy: {
        title: "One studio ring",
        rule: "allow",
        scope: { tools: ["voice.request_call"] },
        limits: { count_per_day: 1 },
      },
    },
    ws,
  );
  const request = "Call me to review the sample.";
  const reason = "Check the catalogue cover together";
  app.ai.turns.push({
    when: request,
    steps: [
      () => ({ tool: { name: "voice.request_call", input: { reason } } }),
      () => ({ text: "Calling now." }),
    ],
  });
  const ring = async () => {
    const sent = (await app.call(
      "messages.send",
      { conversation_id: chat.id, text: request },
      ws,
    )) as MessageSent;
    await expect.poll(() => app.call("runs.get", { id: sent.run_id }, ws)).toMatchObject({ state: "done" });
    const offer = (await app.call("voice.incoming_calls")) as IncomingCall;
    expect(offer).toMatchObject({
      workspace_id: ws,
      conversation_id: chat.id,
      agent_id: chat.agent_ids[0],
      reason,
    });
    return offer;
  };
  return { ws, chat, reason, ring };
}

test("two paired devices race to answer and the winner can follow a spoken task after reload", async ({
  app,
  page,
  browser,
}) => {
  const { ws, chat, reason, ring } = await studio(app);
  const helper = (await app.call("agents.create", { name: "Nila" }, ws)) as Agent;
  const words = "Ask Nila to check the palette in the background.";
  const title = "Verify the cover colours";
  const result = "The cover uses fern green.";
  const first = "Nila is checking.";
  const second = "You can keep talking.";
  const delegate = (title: string) => ({
    tool: { name: "tasks.delegate", input: { agent: helper.name, title, background: true } },
  });
  const gate = Promise.withResolvers<void>();
  let outputs: unknown[] = [];
  app.ai.turns.push(
    {
      when: words,
      steps: [
        () => delegate(title),
        () => delegate("Repeat the colour check"),
        (out) => {
          outputs = out;
          return { text: first + " " + second };
        },
      ],
    },
    {
      when: title,
      steps: [
        async () => {
          await gate.promise;
          return { text: result };
        },
      ],
    },
  );
  const jobs = () => app.call("tasks.chat_jobs", { id: chat.id }, ws) as Promise<ChatJobs>;
  const other = await browser.newContext();
  try {
    const a = await owner(app, page, "Studio laptop");
    const b = await owner(app, await other.newPage(), "Studio tablet");
    expect(a.id).not.toEqual(b.id);
    const offer = await ring();
    const owners = [a, b];
    await Promise.all(
      owners.map(async ({ ring: banner }) => {
        await expect(banner).toContainText(reason);
        await banner.getByRole("button", { name: "Answer call" }).click();
      }),
    );
    // Only hold the outgoing requests. The real engine chooses the winner.
    for (const device of owners) {
      await expect.poll(() => device.pickups.map((p) => p.id)).toEqual([offer.id]);
    }
    for (const device of owners) device.pickups[0]!.send();
    const joined = () => Promise.all(owners.map((d) => d.dialog.isVisible()));
    await expect.poll(async () => (await joined()).filter(Boolean)).toHaveLength(1);
    const [winner, loser] = (await a.dialog.isVisible()) ? [a, b] : [b, a];
    await expect(loser.page.getByText("This call is no longer ringing.", { exact: true })).toBeVisible();
    for (const device of owners) {
      await expect(device.ring).toHaveCount(0);
      expect((await device.speech.state()).starts).toBe(0);
    }
    expect(await app.call("voice.incoming_calls")).toBeNull();
    const { dialog, speech } = winner;
    await expect(dialog).toContainText("Catalogue studio");
    await dialog.getByRole("button", { name: "Start talking" }).click();
    await expect(dialog.getByRole("status")).toHaveText("Listening");
    await speech.speak(words);
    await expect.poll(speech.state).toMatchObject({ speaking: [first] });
    expect(outputs).toHaveLength(2);
    expect(JSON.stringify(outputs[1])).toContain("This spoken request already has a background task.");
    await expect
      .poll(jobs)
      .toMatchObject({ active: 1, jobs: [{ title, agent_id: helper.id, run_state: "working" }] });
    const job = (await jobs()).jobs[0]!;
    expect(job.run_id).toBeTruthy();
    await speech.next();
    await expect(dialog.locator("mark")).toHaveText(second);
    await speech.speak("Pause reading.");
    await expect(dialog.getByRole("button", { name: "Resume reading" })).toBeVisible();
    await speech.speak("Resume reading.");
    await expect.poll(speech.state).toMatchObject({ speaking: [first, second, second] });
    await dialog.getByRole("button", { name: "Open chat" }).click();
    await expect(dialog).toHaveCount(0);
    expect(await speech.state()).toMatchObject({ starts: 1, open: 0 });
    await expect.poll(() => speech.heard).toMatchObject([{ upto: first.length }]);
    await expect(winner.page).toHaveURL(app.url + "/chat/" + chat.id);
    const tasks = winner.page.getByRole("region", { name: "Background tasks" });
    const chip = tasks.getByRole("button", { name: new RegExp(title) });
    await expect(chip).toHaveAccessibleName(/Working/);
    await winner.page.reload();
    await expect(chip).toHaveAccessibleName(/Working/);
    await expect(winner.ring).toHaveCount(0);
    expect((await speech.state()).starts).toBe(0);
    await expect(dialog).toHaveCount(0);
    gate.resolve();
    await expect(chip).toHaveAccessibleName(/New result/);
    await chip.click();
    await expect(tasks.getByText(result)).toBeVisible();
    expect(await jobs()).toMatchObject({
      active: 0,
      completed: 1,
      jobs: [{ id: job.id, run_id: job.run_id, result }],
    });
    expect(speech.requests).toMatchObject([
      {
        conversation_id: chat.id,
        text: words,
        spoken: true,
        expected_agents: chat.agent_ids,
        to: chat.agent_ids,
      },
    ]);
    await expect(loser.dialog).toHaveCount(0);
    expect(loser.speech.requests).toEqual([]);
    expect((await loser.speech.state()).starts).toBe(0);
  } finally {
    gate.resolve();
    await other.close();
  }
});

test("losing the engine during an incoming call leaves unfinished speech in the original draft", async ({
  app,
  page,
}) => {
  const { ws, chat, ring } = await studio(app);
  const speech = await syntheticSpeech(page);
  await app.open(page, "/chat/" + chat.id, ws);
  const draft = page.locator("textarea[data-message]").first();
  await draft.fill("Private outline");
  const offer = await ring();
  await page.getByRole("button", { name: "Answer call" }).click();
  const dialog = page.getByRole("dialog", { name: "Voice mode" });
  await dialog.getByRole("button", { name: "Start talking" }).click();
  await expect(dialog.getByRole("status")).toHaveText("Listening");
  // No final punctuation. The words should never start work or displace the typed draft.
  const partial = "Ask Nila to check";
  await speech.speak(partial);
  await expect(dialog.getByRole("status")).toHaveText("Listening");
  await app.kill();
  await expect(dialog).toHaveCount(0);
  await expect.poll(speech.state).toMatchObject({ starts: 1, open: 0 });
  const offline = page.getByText("Chausar is not responding", { exact: true });
  await expect(offline).toBeVisible();
  await app.restart();
  await expect(offline).toHaveCount(0, { timeout: 15_000 });
  await expect(draft).toHaveValue("Private outline\n\n" + partial);
  await expect(page.getByRole("button", { name: "Answer call" })).toHaveCount(0);
  await expect(dialog).toHaveCount(0);
  expect(await app.call("voice.answer_call", { id: offer.id })).toBeNull();
  expect(await app.call("tasks.list", {}, ws)).toEqual([]);
  expect(speech.requests).toEqual([]);
  expect(await speech.state()).toMatchObject({ starts: 1, open: 0 });
});
