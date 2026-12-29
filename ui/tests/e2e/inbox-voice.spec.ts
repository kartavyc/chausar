import { execFileSync } from "node:child_process";
import { dirname, join } from "node:path";
import { engineBinary } from "./engine";
import { KEYS } from "./ai";
import { expect, test } from "./fixtures";
import { installLocalSpeech, realSpeech } from "./local-speech";
import { telegramStandIn } from "./telegram-stand-in";

test("only new voice notes after consent go through local Opus decoding and Whisper", async ({
  fresh: app,
  page,
}) => {
  test.setTimeout(100_000);
  const sample = process.env.MEETING_SAMPLE;
  test.skip(
    !sample || !realSpeech,
    "Supply the synthetic Friday meeting sample and local Whisper base model.",
  );
  await page.route(/^https?:\/\/(?!127\.0\.0\.1(?::\d+)?\/)/, (route) => route.abort());
  const ogg = execFileSync(join(dirname(engineBinary()), "ffmpeg"), [
    "-v",
    "error",
    "-nostdin",
    "-i",
    sample!,
    "-ar",
    "48000",
    "-ac",
    "1",
    "-c:a",
    "opus",
    "-strict",
    "experimental",
    "-f",
    "ogg",
    "pipe:1",
  ]);
  const ws = await app.workspace("Local voice inbox");
  await app.call("providers.connect", { id: "openai", key: KEYS.good });
  await installLocalSpeech(app, ws);
  const tg = await telegramStandIn(ogg);
  try {
    tg.pushVoice();
    const { connection_id } = (await app.call(
      "connections.start",
      {
        connector: "telegram",
        config: { base_url: tg.url, long_poll_seconds: 0, poll_seconds: 5, timeout_seconds: 2 },
      },
      ws,
    )) as { connection_id: string };
    await app.call("connections.finish", { connection_id, values: { token: "123:fictional" } }, ws);
    const threads = () => app.call("inbox.threads", { channel: "telegram" }, ws) as Promise<{ id: string }[]>;
    await expect.poll(async () => (await threads()).length, { timeout: 15_000 }).toBe(1);
    const { id } = (await threads())[0]!;
    const view = () =>
      app.call("inbox.thread", { id }, ws) as Promise<{
        messages: { id: string; text: string; meta: { voice_note?: { state: string; reason?: string } } }[];
      }>;
    expect((await view()).messages).toHaveLength(1);
    expect(tg.downloads).toBe(0);
    await app.open(page, "/inbox?t=" + id, ws);
    const settings = page.getByRole("button", { name: "Channels & settings" });
    const optIn = page.getByRole("switch", { name: /Write down voice notes for/ });
    await settings.click();
    await expect(optIn).not.toBeChecked();
    await optIn.click();
    await expect(optIn).toBeChecked();
    await page.keyboard.press("Escape");
    await expect(settings).toBeFocused();
    tg.pushVoice();
    await expect
      .poll(async () => (await view()).messages.map((m) => m.meta?.voice_note?.state ?? "none"), {
        timeout: 60_000,
        intervals: [500, 1000],
      })
      .toEqual(["none", "written_down"]);
    const messages = (await view()).messages;
    expect(messages[1]!.text).toMatch(/report.*friday/i);
    expect(tg.downloads).toBe(1);
    await expect(page.getByText(/Written down from a voice note/i)).toBeVisible();
    await page.getByRole("button", { name: "Listen to voice note" }).click();
    const recording = page.getByLabel("Voice note recording");
    await expect(recording).toHaveAttribute("src", /^blob:/);
    await page.getByRole("button", { name: "Close recording" }).click();
    await expect(recording).toHaveCount(0);
    await settings.click();
    await optIn.click();
    await expect(optIn).not.toBeChecked();
    await page.reload();
    await settings.click();
    await expect(optIn).not.toBeChecked();
    await expect(optIn).toBeEnabled();
    expect(tg.downloads).toBe(1);
    expect(tg.sent).toEqual([]);
  } finally {
    await tg.stop();
  }
});
