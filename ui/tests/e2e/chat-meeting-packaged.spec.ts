import { existsSync, readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import type { Page } from "@playwright/test";
import type { SpeechText } from "../../src/contracts";
import { engineBinary } from "./engine";
import { expect, KEYS, test } from "./fixtures";
import { installLocalSpeech, realSpeech } from "./local-speech";

test.use({ launchOptions: { args: ["--mute-audio", "--autoplay-policy=no-user-gesture-required"] } });

async function syntheticMeeting(page: Page, sample: string) {
  await page.addInitScript((wav) => {
    navigator.mediaDevices.getUserMedia = async () => {
      const ctx = new AudioContext();
      const dest = ctx.createMediaStreamDestination();
      const buffer = await ctx.decodeAudioData(Uint8Array.from(atob(wav), (c) => c.charCodeAt(0)).buffer);
      // A short opening in the first five seconds, then the full report in the next ten.
      const opening = ctx.createBufferSource();
      const report = ctx.createBufferSource();
      opening.buffer = report.buffer = buffer;
      opening.connect(dest);
      report.connect(dest);
      opening.start(ctx.currentTime + 0.25, 0, 2.4);
      report.start(ctx.currentTime + 6);
      const track = dest.stream.getAudioTracks()[0]!;
      const stop = track.stop.bind(track);
      track.stop = () => {
        stop();
        void ctx.close();
        sessionStorage.setItem("mic", track.readyState);
      };
      return dest.stream;
    };
  }, readFileSync(sample).toString("base64"));
}

async function dropSecondReply(page: Page, origin: string, ws: string) {
  const forbidden: string[] = [];
  const clips: Buffer[] = [];
  const replies: SpeechText[] = [];
  await page.route("**/*", (route) => {
    const url = new URL(route.request().url());
    if (url.origin === origin) return route.continue();
    forbidden.push(url.origin);
    return route.abort();
  });
  await page.routeWebSocket(/.*/, (socket) => {
    if (socket.url() !== origin.replace("http", "ws") + "/rpc") {
      forbidden.push(new URL(socket.url()).origin);
      return socket.close();
    }
    const server = socket.connectToServer();
    const pending = new Set<number>();
    socket.onMessage((raw) => {
      const { id, op, workspace, input } = JSON.parse(String(raw));
      if (op === "voice.hear_local") {
        expect(workspace).toBe(ws);
        expect(input).toMatchObject({
          language: "en",
          expected_listen: "this_computer",
          expected_keep: false,
        });
        clips.push(Buffer.from(input.audio, "base64").subarray(44));
        pending.add(id);
      } else if (input?.audio || ["voice.hear", "voice.live", "voice.setup", "messages.send"].includes(op)) {
        forbidden.push(op);
        return;
      }
      server.send(raw);
    });
    server.onMessage((raw) => {
      const frame = JSON.parse(String(raw));
      if (pending.delete(frame.id) && frame.ok) {
        replies.push(frame.ok);
        // Whisper finished, but the window will close before it can save this reply.
        if (replies.length === 2) return;
      }
      socket.send(raw);
    });
  });
  return { clips, replies, forbidden };
}

test("bundled speech resumes an interrupted meeting from the last saved reply", async ({ page, fresh }) => {
  const sample = process.env.MEETING_SAMPLE;
  test.skip(
    !realSpeech || !sample,
    "Supply the local Whisper base model and synthetic Friday meeting sample.",
  );
  test.setTimeout(120_000);
  // Never fall back to a development copy of whisper-cli for this test.
  const bundled = existsSync(join(dirname(engineBinary()), "whisper-cli"));
  test.skip(!bundled && process.env.CHAUSAR_TEST_RELEASE !== "1", "Requires packaged Whisper.");
  expect(bundled).toBe(true);
  const ws = await fresh.workspace("Friday review");
  // Open the chat with the fixture's loopback provider. Meeting audio must bypass it.
  await fresh.call("providers.connect", { id: "openai", key: KEYS.good });
  const chat = (await fresh.call("conversations.create", {}, ws)) as { id: string };
  await installLocalSpeech(fresh, ws);
  await fresh.call("voice.setup", { listen: "openai", agree_outside: true, keep: true }, ws);
  fresh.ai.seen = [];

  await syntheticMeeting(page, sample!);
  const { clips, replies, forbidden } = await dropSecondReply(page, fresh.url, ws);
  const button = (name: string) => page.getByRole("button", { name, exact: true });
  const openMeetings = async () => {
    await button("Tools").click();
    await page.getByRole("menuitem", { name: "Meeting notes", exact: true }).click();
  };
  await fresh.open(page, "/chat/" + chat.id, ws);
  const draft = page.locator("textarea[data-message]").first();
  const privateText = "Check the estimate before sending";
  await expect(draft).toBeEditable();
  await draft.fill(privateText);
  await openMeetings();
  await page.getByRole("textbox", { name: /Meeting name/ }).fill("Report review");
  await page.getByRole("checkbox", { name: /agreed to be recorded/ }).click();
  await page.getByRole("checkbox", { name: "Transcribe on this computer while recording" }).click();
  await button("Record meeting").click();
  await expect.poll(() => replies.length, { timeout: 65_000 }).toBe(2);
  const first = "[00:00] " + replies[0]!.text;
  expect(replies[0]!.text).toMatch(/\w/);
  expect(replies[1]!.text).toMatch(/report.*Friday/i);
  await expect(page.getByRole("region", { name: "Transcript and notes" })).toHaveText(first);
  await page.reload();
  expect(await page.evaluate(() => sessionStorage.getItem("mic"))).toBe("ended");
  await expect(draft).toHaveValue(privateText);
  await openMeetings();
  await page.getByRole("button", { name: /Report review.*Interrupted/ }).click();
  const notes = page.getByRole("textbox", { name: "Transcript and notes" });
  await expect(notes).toHaveValue(first);
  const download = page.waitForEvent("download");
  await page.getByRole("link", { name: "Download audio" }).click();
  const audio = readFileSync(await (await download).path());
  expect(audio.toString("ascii", 0, 4)).toBe("RIFF");
  const pcm = audio.subarray(44);
  expect(clips).toHaveLength(2);
  const live = Buffer.concat(clips);
  expect(pcm.subarray(0, live.length).equals(live)).toBe(true);

  await button("Resume transcription").click();
  await expect(notes).toHaveValue(/\[00:05\] .*report.*Friday/i, { timeout: 45_000 });
  expect(replies).toHaveLength(3);
  const recovered = first + "\n[00:05] " + replies[2]!.text;
  await expect(notes).toHaveValue(recovered);
  await expect(notes).toBeEditable();
  await page.reload();
  await openMeetings();
  await page.getByRole("button", { name: /Report review.*Interrupted/ }).click();
  await expect(notes).toHaveValue(recovered);
  await expect(button("Resume transcription")).toHaveCount(0);
  expect(clips).toHaveLength(3);
  expect(clips[2]!.equals(pcm.subarray(clips[0]!.length))).toBe(true);
  for (const reply of replies) {
    expect(reply.listen).toBe("this_computer");
    expect(reply.kept_id).toBeUndefined();
  }
  await button("Close").click();
  await expect(draft).toHaveValue(privateText);
  expect(await fresh.call("voice.status", {}, ws)).toMatchObject({ listen: "openai", keep: true, kept: 0 });
  expect(forbidden).toEqual([]);
  expect(fresh.ai.seen).toEqual([]);
});
