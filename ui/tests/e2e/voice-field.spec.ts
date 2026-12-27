import { readFileSync } from "node:fs";
import type { Page } from "@playwright/test";
import { expect, KEYS, test, type Stage } from "./fixtures";
import { installLocalSpeech, realSpeech } from "./local-speech";

test.use({ launchOptions: { args: ["--mute-audio", "--autoplay-policy=no-user-gesture-required"] } });
const key = "ControlOrMeta+Shift+y";
const dialog = (page: Page) => page.getByRole("dialog", { name: "Dictate into this field" });
const button = (page: Page, name: string) => dialog(page).getByRole("button", { name, exact: true });
const mic = (page: Page) => page.evaluate(() => sessionStorage.getItem("test-mic"));
const speechSample = realSpeech && process.env.MEETING_SAMPLE;
async function prepare(page: Page, app: Stage, real = false) {
  await app.call("providers.connect", { id: "openai", key: KEYS.good });
  const ws = await app.workspace("Studio");
  await app.call("voice.setup", { listen: "openai", agree_outside: true, keep: true }, ws);
  const sent: string[] = [];
  if (real && speechSample) await installLocalSpeech(app, ws);
  await page.routeWebSocket("**/rpc", (socket) => {
    const server = socket.connectToServer();
    socket.onMessage((raw) => {
      const m = JSON.parse(String(raw));
      if (m.input?.audio || ["messages.send", "agents.draft", "content.generate"].includes(m.op))
        sent.push(m.op);
      if (!real || !speechSample) {
        const ok = (value: unknown) => socket.send(JSON.stringify({ id: m.id, ok: value }));
        if (m.op === "voice.local_status")
          return ok({ ready: true, listen: "this_computer", keep: false, hindi: true, missing: [], kept: 0 });
        if (
          m.op === "voice.hear_local" &&
          m.input.expected_listen === "this_computer" &&
          m.input.expected_keep === false &&
          m.input.audio?.length > 4000
        )
          return ok({ text: "Report due on Friday", seconds: 1, ms: 200, listen: "this_computer" });
      }
      server.send(raw);
    });
  });
  // A synthetic stream only. Never fall through to the system microphone.
  await page.addInitScript(
    (wav) => {
      navigator.mediaDevices.getUserMedia = async () => {
        const ctx = new AudioContext();
        const dest = ctx.createMediaStreamDestination();
        const src = wav ? ctx.createBufferSource() : ctx.createOscillator();
        if (src instanceof AudioBufferSourceNode)
          src.buffer = await ctx.decodeAudioData(Uint8Array.from(atob(wav), (c) => c.charCodeAt(0)).buffer);
        src.connect(dest);
        sessionStorage.setItem("test-mic", "on");
        src.onended = () => {
          if (sessionStorage.getItem("test-mic") === "on") sessionStorage.setItem("test-mic", "spoken");
        };
        src.start(ctx.currentTime + 0.15);
        if (!wav) src.stop(ctx.currentTime + 0.95);
        const track = dest.stream.getAudioTracks()[0]!;
        const stop = track.stop.bind(track);
        track.stop = () => {
          stop();
          sessionStorage.setItem("test-mic", "off");
          void ctx.close();
        };
        return dest.stream;
      };
    },
    real && speechSample ? readFileSync(speechSample).toString("base64") : "",
  );
  return { ws, sent };
}

test("review local dictation before replacing selected agent instructions and preserve workspace speech preferences", async ({
  fresh: app,
  page,
}, info) => {
  test.setTimeout(75000);
  const { ws, sent } = await prepare(page, app, true);
  const { id } = (await app.call(
    "agents.create",
    { name: "Planner", instructions: "Start here. Keep this." },
    ws,
  )) as { id: string };
  await app.open(page, "/agents/" + id, ws);
  const field = page.getByRole("textbox", { name: "How it should work" });
  await expect(field).toHaveValue("Start here. Keep this.");
  await field.focus();
  await field.evaluate((el) => (el as HTMLTextAreaElement).setSelectionRange(0, 11));
  await page.keyboard.press(key);
  await expect(dialog(page)).toContainText("How it should work");
  expect(await mic(page)).toBeNull();
  await button(page, "Start recording").click();
  await expect.poll(() => mic(page), { timeout: 15000 }).toBe("spoken");
  await page.keyboard.press(key);
  const draft = dialog(page).getByRole("textbox", { name: "Review transcript" });
  await expect(draft).toHaveValue(/report.*Friday/i, { timeout: 45000 });
  expect(await mic(page)).toBe("off");
  expect(sent).toEqual(["voice.hear_local"]);
  expect(await app.call("voice.status", {}, ws)).toMatchObject({ listen: "openai", keep: true, kept: 0 });
  expect(await app.call("agents.get", { id }, ws)).toMatchObject({ instructions: "Start here. Keep this." });
  await draft.fill("Report due on Monday.");
  await page.screenshot({ path: info.outputPath("review.png") });
  await button(page, "Replace selection").click();
  await expect(field).toHaveValue("Report due on Monday. Keep this.");
  await expect(field).toBeFocused();
  await field.press("Tab");
  await expect
    .poll(() => app.call("agents.get", { id }, ws))
    .toMatchObject({ instructions: "Report due on Monday. Keep this." });
});
test("a Content caption keeps its draft on cancel, releases on blur and accepts reviewed text only", async ({
  fresh: app,
  page,
}, info) => {
  const { ws, sent } = await prepare(page, app);
  await app.open(page, "/content", ws);
  const title = page.getByRole("textbox", { name: "Headline", exact: true });
  await title.fill("Career coaching");
  await page.screenshot({ path: info.outputPath("content.png") });
  await page.getByRole("button", { name: "Carousel", exact: true }).click();
  const field = page.getByRole("textbox", { name: "Shared caption" });
  await field.fill("Tomorrow. ");
  await field.press(key);
  await button(page, "Start recording").click();
  await expect.poll(() => mic(page)).toBe("on");
  await page.evaluate(() => window.dispatchEvent(new Event("blur")));
  await expect.poll(() => mic(page)).toBe("off");
  await page.keyboard.press("Escape");
  await expect(field).toHaveValue("Tomorrow. ");
  expect(sent).toEqual([]);
  await field.press(key);
  await button(page, "Start recording").click();
  await expect.poll(() => mic(page)).toBe("spoken");
  await button(page, "Stop and review").click();
  const draft = dialog(page).getByRole("textbox", { name: "Review transcript" });
  await expect(draft).toHaveValue("Report due on Friday");
  await draft.fill("x".repeat(2200));
  await expect(button(page, "Insert text")).toBeDisabled();
  await draft.fill("Prepare for interviews.");
  await button(page, "Insert text").click();
  await expect(field).toHaveValue("Tomorrow. Prepare for interviews.");
  expect(sent).toEqual(["voice.hear_local"]);
  expect(await app.call("content.projects", {}, ws)).toEqual([]);
});

test("credential inputs never offer dictation or take the shortcut", async ({ fresh: app, page }) => {
  const { ws, sent } = await prepare(page, app);
  const { id } = (await app.call("conversations.create", { title: "Connect" }, ws)) as { id: string };
  await app.open(page, "/chat/" + id, ws);
  await page
    .getByRole("textbox", { name: "Message Chausar" })
    .first()
    .fill("Connect T3 Code http://127.0.0.1:3768/mcp");
  await page.getByRole("button", { name: "Connect an app", exact: true }).click();
  const editor = page.getByRole("dialog", { name: "Add a tool server" });
  await editor.locator("input[type=password]").press(key);
  await expect(dialog(page)).toHaveCount(0);
  await expect(editor.getByRole("button", { name: "Dictate into this field" })).toHaveCount(0);
  expect(await mic(page)).toBeNull();
  expect(sent).toEqual([]);
});

test("an agent edit from another window interrupts recording without overwriting it", async ({
  page,
  fresh: app,
}) => {
  const { ws, sent } = await prepare(page, app);
  const { id } = (await app.call(
    "agents.create",
    { name: "Writer", instructions: "The first version" },
    ws,
  )) as { id: string };
  await app.open(page, "/agents/" + id, ws);
  const field = page.getByRole("textbox", { name: "How it should work" });
  await field.press(key);
  await button(page, "Start recording").click();
  await expect.poll(() => mic(page)).toBe("on");
  await app.call("agents.update", { id, instructions: "Revised from another window" }, ws);
  await expect(dialog(page).getByRole("alert")).toContainText("The field changed");
  await expect.poll(() => mic(page)).toBe("off");
  await expect(button(page, "Insert text")).toHaveCount(0);
  await button(page, "Cancel").click();
  await expect(field).toHaveValue("Revised from another window");
  expect(sent).toEqual([]);
});

test("a missing local model does not use workspace cloud speech or launch a download", async ({
  fresh: app,
  page,
}) => {
  const { ws, sent } = await prepare(page, app);
  const requests: string[] = [];
  await page.routeWebSocket("**/rpc", (socket) => {
    const server = socket.connectToServer();
    socket.onMessage((raw) => {
      const m = JSON.parse(String(raw));
      if (m.op === "voice.local_status") {
        socket.send(
          JSON.stringify({
            id: m.id,
            ok: {
              ready: false,
              listen: "this_computer",
              keep: false,
              hindi: false,
              missing: [
                {
                  what: "The speech model is not on this computer yet.",
                  step: "",
                  fix_op: "content.tool_install",
                  size_bytes: 148000000,
                },
              ],
              kept: 0,
            },
          }),
        );
        return;
      }
      if (m.op === "content.tool_install" || m.input?.audio) {
        requests.push(m.op);
        return;
      }
      server.send(raw);
    });
  });
  await app.open(page, "/content", ws);
  await page.getByRole("button", { name: "Dictate into this field", exact: true }).first().click();
  await expect(dialog(page)).toContainText("The speech model is not on this computer yet.");
  await expect(dialog(page).getByRole("button", { name: /Download it/ })).toBeVisible();
  await expect(button(page, "Start recording")).toBeHidden();
  await button(page, "Cancel").click();
  expect(await mic(page)).toBeNull();
  expect([...requests, ...sent]).toEqual([]);
});
