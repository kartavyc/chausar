import AxeBuilder from "@axe-core/playwright";
import type { Page } from "@playwright/test";
import type { Conversation, MessageSent } from "../../src/contracts";
import { expect, test } from "./fixtures";

test.use({ launchOptions: { args: ["--mute-audio"] } });
async function simulation(page: Page, hasSpeech = true) {
  await page.addInitScript((local) => {
    const state = { spoken: [] as string[], stops: 0, mic: 0 };
    Object.assign(window, { simulation: state });
    navigator.mediaDevices.getUserMedia = async () => {
      state.mic++;
      throw new DOMException("blocked", "NotAllowedError");
    };
    navigator.mediaDevices.enumerateDevices = async () => [];
    Object.defineProperty(window, "SpeechSynthesisUtterance", {
      value: class {
        constructor(public text: string) {}
      },
    });
    let current: SpeechSynthesisUtterance | undefined;
    Object.defineProperty(window, "speechSynthesis", {
      value: {
        getVoices: () => [{ name: "Test", voiceURI: "demo", lang: "en-IN", localService: local }],
        speak: (u: SpeechSynthesisUtterance) => {
          current = u;
          state.spoken.push(u.text);
          u.onstart?.({} as SpeechSynthesisEvent);
        },
        cancel: () => {
          if (current) {
            state.stops++;
            current.onend?.({} as SpeechSynthesisEvent);
            current = undefined;
          }
        },
        addEventListener: () => {},
        removeEventListener: () => {},
      },
    });
  }, hasSpeech);
  const state = () =>
    page.evaluate(
      () =>
        (window as unknown as { simulation: { spoken: string[]; mic: number; stops: number } }).simulation,
    );
  const d = page.getByRole("dialog", { name: "Voice mode" });
  const button = (name: string) => d.getByRole("button", { name, exact: true });
  const open = async () => {
    await page.getByRole("button", { name: "Voice mode" }).click();
    await expect(d).toBeVisible();
  };
  const type = d.getByRole("textbox", { name: "Type a message" });
  return { d, button, state, open, type };
}

test("type and listen never asks for a mic, separates unsent drafts and stops only playback", async ({
  page,
  app,
}, info) => {
  const ws = await app.workspace("Interview notes");
  const { d, button, state, open, type } = await simulation(page);
  const requests: string[] = [];
  const sends: string[] = [];
  await page.on("websocket", (ws) =>
    ws.on("framesent", ({ payload }) => {
      const m = JSON.parse(String(payload));
      if (["voice.hear", "voice.hear_local", "voice.live", "voice.live_frames", "runs.stop"].includes(m.op))
        requests.push(m.op);
      if (m.op === "messages.send") sends.push(m.input.text);
    }),
  );
  await app.open(page, "/chat/new", ws);
  const draft = page.getByRole("textbox", { name: /Message Chausar/ });
  await draft.fill("Never speak this draft");
  await open();
  await expect(button("Preview device voice")).toBeVisible();
  await page.screenshot({ path: info.outputPath("setup.png"), animations: "disabled" });
  await button("Preview device voice").click();
  await button("Stop sample").click();
  await button("Type and listen").click();
  await expect(type).toBeFocused();
  await type.fill("What should I prepare?");
  await type.press("Enter");
  await expect(button("Stop reading")).toBeVisible();
  await expect(d).not.toContainText("Never speak this draft");
  await page.screenshot({ path: info.outputPath("speaking.png"), animations: "disabled" });
  await page.keyboard.press("Alt+i");
  await expect(button("Stop reading")).toBeHidden();
  await expect.poll(state).toMatchObject({
    mic: 0,
    stops: 2,
    spoken: ["Here’s how a reply will sound.", "Here is a short answer."],
  });
  await page.setViewportSize({ width: 390, height: 760 });
  await type.fill("Follow-up for later");
  await type.press("Enter");
  await expect(type).toHaveValue("Follow-up for later\n");
  expect(sends).toEqual(["What should I prepare?"]);
  await page.screenshot({ path: info.outputPath("narrow.png"), animations: "disabled" });
  expect(await d.evaluate((el) => el.scrollWidth <= el.clientWidth)).toBe(true);
  const violations = (await new AxeBuilder({ page }).withTags(["wcag2a", "wcag2aa", "wcag22aa"]).analyze())
    .violations;
  expect(violations.map((v) => [v.id, v.nodes.map((n) => n.target)])).toEqual([]);
  await page.keyboard.press("Escape");
  await expect(draft).toHaveValue("Never speak this draft");
  await page.getByRole("button", { name: "Saved drafts (1)" }).click();
  await expect(page.getByRole("dialog")).toContainText("Follow-up for later");
  expect(sends).toEqual(["What should I prepare?"]);
  expect(requests).toEqual([]);
});

test("a delayed voice Stop refuses a replacement and a new Stop works", async ({ app, page }, info) => {
  const ws = await app.workspace("Work room");
  const { id } = (await app.call("conversations.create", { title: "Call with Chausar" }, ws)) as Conversation;
  const { button, open, type, d, state } = await simulation(page, false);
  let delayed: (() => void) | undefined;
  let expected: string[] | undefined;
  await page.routeWebSocket("**/rpc", (socket) => {
    const host = socket.connectToServer();
    socket.onMessage((msg) => {
      const req = JSON.parse(String(msg));
      if (req.op === "runs.stop" && !delayed) {
        expected = req.input.expected_run_ids;
        delayed = () => host.send(msg);
      } else host.send(msg);
    });
  });
  const active = async () =>
    ((await app.call("conversations.get", { id }, ws)) as Conversation).active.map((x) => x.id);
  await app.open(page, "/chat/" + id, ws);
  await open();
  await expect(button("Preview device voice")).toHaveCount(0);
  await button("Type without a mic").click();
  await type.fill("Share a long list of sales channels");
  await button("Send").click();
  await expect(button("Stop work")).toBeVisible();
  await page.screenshot({ path: info.outputPath("working.png"), animations: "disabled" });
  const first = await active();
  await button("Stop work").click();
  await expect.poll(() => expected).toEqual(first);
  await app.call("runs.stop", { id: first[0] }, ws);
  const second = (await app.call(
    "messages.send",
    { conversation_id: id, text: "New long list" },
    ws,
  )) as MessageSent;
  delayed!();
  await expect(d.getByText(/The work in this chat changed/)).toBeVisible();
  expect(await active()).toEqual([second.run_id]);
  await button("Stop work").click();
  await expect.poll(active).toEqual([]);
  await expect(d.getByText("Work stopped", { exact: true })).toBeVisible();
  expect(await state()).toMatchObject({ mic: 0, spoken: [] });
  await button("Open chat").click();
  await expect(d).toBeHidden();
});

test("hiding voice mode stops sound, keeps unfinished text in its own workspace and never reopens the mic", async ({
  page,
  app,
}) => {
  const ws = await app.workspace("Campaign one");
  const other = await app.workspace("Campaign two");
  const { button, open, type, state } = await simulation(page);
  await app.open(page, "/chat/new", ws);
  await open();
  await button("Type and listen").click();
  await type.fill("Who can help?");
  await type.press("Enter");
  await expect(button("Stop reading")).toBeVisible();
  await type.fill("Do not say these notes");
  const visible = (value: boolean) =>
    page.evaluate((show) => {
      Object.defineProperty(document, "hidden", { configurable: true, value: !show });
      document.dispatchEvent(new Event("visibilitychange"));
    }, value);
  await visible(false);
  await expect.poll(state).toMatchObject({ stops: 1, mic: 0 });
  await visible(true);
  await expect(type).toHaveValue("Do not say these notes");
  await expect(button("Read aloud")).toHaveAttribute("aria-pressed", "false");
  await page.keyboard.press("Alt+m");
  expect((await state()).mic).toBe(0);
  await button("End").click();
  const drafts = page.getByRole("button", { name: "Saved drafts (1)" });
  await expect(drafts).toBeVisible();
  await app.open(page, "/chat/new", other);
  await expect(page.getByRole("button", { name: /Who can read this chat/ })).toContainText("Campaign two");
  await expect(drafts).toHaveCount(0);
  await app.open(page, "/chat/new", ws);
  await drafts.click();
  await expect(page.getByRole("dialog")).toContainText("Do not say these notes");
});

test("a missing send confirmation is parked for review without automatically retrying", async ({
  page,
  app,
}) => {
  const ws = await app.workspace("Receipt checks");
  const { id } = (await app.call("conversations.create", { title: "Delivery" }, ws)) as Conversation;
  const { button, open, type } = await simulation(page);
  let attempts = 0;
  await page.routeWebSocket("**/rpc", (socket) => {
    const host = socket.connectToServer();
    socket.onMessage((msg) => {
      const req = JSON.parse(String(msg));
      if (req.op === "messages.send") {
        attempts++;
        return socket.send(
          JSON.stringify({ id: req.id, error: { code: "uncertain", message: "Delivery not confirmed" } }),
        );
      }
      host.send(msg);
    });
  });
  await app.open(page, "/chat/" + id, ws);
  await open();
  await button("Type and listen").click();
  await type.fill("One request only");
  await type.press("Enter");
  await expect(type).toHaveValue("");
  await expect(button("Send")).toBeDisabled();
  await button("End").click();
  await page.getByRole("button", { name: "Saved drafts (1)" }).click();
  await expect(page.getByRole("dialog")).toContainText("Delivery not confirmed");
  await expect(page.getByRole("dialog")).toContainText("One request only");
  expect(attempts).toBe(1);
});

test("Voice mode and its unsent draft stay with the agent named at the start", async ({
  page,
  app,
}, info) => {
  const ws = await app.workspace("Proof desk");
  const primary = (await app.call("agents.create", { name: "Meera" }, ws)) as { id: string };
  const next = (await app.call("agents.create", { name: "Nila" }, ws)) as { id: string };
  const select = (id: string, expected: number) =>
    app.call("briefings.primary_save", { agent_id: id, expected, daily: 0 }, ws);
  await select(primary.id, 0);
  const { d, open, button, type, state } = await simulation(page);
  await app.open(page, "/", ws);
  const current = page.locator("[data-home-primary]");
  await expect(current).toContainText("Meera");
  await open();
  await expect(d.locator("header")).toContainText("Meera");
  await button("Type and listen").click();
  await type.fill("Review my launch notes.");
  await select(next.id, 1);
  await expect(current).toContainText("Nila");
  await expect(d.locator("header")).toContainText("Meera", { timeout: 1500 });
  await type.press("Enter");
  await expect(button("Stop reading")).toBeVisible();
  const rooms = (await app.call("conversations.list", {}, ws)) as Conversation[];
  expect(rooms.map((r) => r.agent_ids)).toEqual([[primary.id]]);
  await type.fill("An unsent question for Meera");
  await page.keyboard.press("Escape");
  await expect(current).toContainText("Nila");
  await page.getByRole("button", { name: "Saved drafts (1)" }).click();
  await page.getByRole("button", { name: "Open draft", exact: true }).click();
  await expect(page.locator("textarea[data-message]")).toHaveValue("An unsent question for Meera");
  await expect(current).toContainText("Meera");
  await page.reload();
  await expect(current).toContainText("Meera");
  await page.screenshot({ path: info.outputPath("voice-home-target.png") });
  expect((await state()).mic).toBe(0);
});
test("an unavailable Home agent cannot silently turn a voice request into a chat with the lead", async ({
  page,
  app,
}) => {
  const ws = await app.workspace("Hidden speaker");
  const primary = (await app.call("agents.create", { name: "Amal" }, ws)) as { id: string };
  await app.call("briefings.primary_save", { agent_id: primary.id, expected: 0, daily: 0 }, ws);
  const { d, open, button, type, state } = await simulation(page);
  await app.open(page, "/", ws);
  const current = page.locator("[data-home-primary]");
  await expect(current).toContainText("Amal");
  await open();
  await button("Type and listen").click();
  await type.fill("Read the next project summary");
  await app.call("agents.update", { id: primary.id, hidden: true }, ws);
  await expect(current).toContainText("Choose an agent");
  await type.press("Enter");
  await expect(d).toContainText("This agent is unavailable.");
  await expect(type).toHaveValue("Read the next project summary");
  expect(await app.call("conversations.list", {}, ws)).toEqual([]);
  expect((await state()).mic).toBe(0);
  await page.keyboard.press("Escape");
  await page.getByRole("button", { name: "Saved drafts (1)" }).click();
  await page.getByRole("button", { name: "Open draft", exact: true }).click();
  await expect(page.getByText(/This draft’s agent is unavailable/)).toBeVisible();
});
