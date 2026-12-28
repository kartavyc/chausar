import { chmodSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { installLocalSpeech, realSpeech } from "./local-speech";
import { join } from "node:path";
import type { Page } from "@playwright/test";
import { expect, test } from "./fixtures";
import { KEYS } from "./ai";

test.use({ launchOptions: { args: ["--mute-audio", "--autoplay-policy=no-user-gesture-required"] } });

test.beforeEach(async ({ fresh }) => {
  await fresh.call("providers.connect", { id: "openai", key: KEYS.good });
});

async function microphone(page: Page, wav = "") {
  await page.addInitScript((sample) => {
    navigator.mediaDevices.getUserMedia = async () => {
      const ctx = new AudioContext();
      const dest = ctx.createMediaStreamDestination();
      const src = sample ? ctx.createBufferSource() : ctx.createOscillator();
      if (src instanceof AudioBufferSourceNode)
        src.buffer = await ctx.decodeAudioData(Uint8Array.from(atob(sample), (c) => c.charCodeAt(0)).buffer);
      src.connect(dest);
      src.start();
      const track = dest.stream.getAudioTracks()[0]!;
      const stop = track.stop.bind(track);
      track.stop = () => {
        stop();
        void ctx.close();
        sessionStorage.setItem("mic", "stopped");
      };
      sessionStorage.setItem("mic", "open");
      return dest.stream;
    };
  }, wav);
}

const button = (page: Page, name: string) => page.getByRole("button", { name, exact: true });

async function begin(page: Page, choose?: () => Promise<void>) {
  await page.getByRole("button", { name: "Tools", exact: true }).click();
  await page.getByRole("menuitem", { name: "Meeting notes", exact: true }).click();
  await expect(button(page, "Record meeting")).toBeDisabled();
  await expect.poll(() => page.evaluate(() => sessionStorage.getItem("mic"))).toBeNull();
  await page.getByRole("textbox", { name: /Meeting name/ }).fill("Friday review");
  await page.getByRole("checkbox", { name: /agreed to be recorded/ }).click();
  await choose?.();
  await button(page, "Record meeting").click();
  await expect(page.getByText("00:01", { exact: true })).toBeVisible();
}

test("meeting recovery, private audio, manual transcription and reviewed follow-up", async ({
  page,
  fresh,
}, info) => {
  const ws = await fresh.workspace("Meeting room");
  const sample = process.env.MEETING_SAMPLE;
  if (realSpeech) {
    if (!sample) throw new Error("Set MEETING_SAMPLE for the real transcription test.");
    test.setTimeout(90_000);
    await installLocalSpeech(fresh, ws);
  } else {
    const whisper = join(fresh.home, "meeting-whisper");
    writeFileSync(
      whisper,
      '#!/bin/sh\nwhile [ $# -gt 0 ]; do case "$1" in -of) out="$2"; shift;; -f) wav="$2"; shift;; esac; shift; done\n[ -s "$wav" ] || exit 3\necho "Report due on Friday" > "$out.txt"\n',
    );
    chmodSync(whisper, 0o755);
    await fresh.call("settings.set", { key: "voice.stand_in", value: whisper });
  }
  await fresh.call("voice.setup", { listen: "openai", agree_outside: true, keep: true }, ws);
  await microphone(page, realSpeech && sample ? readFileSync(sample).toString("base64") : "");
  const audio: string[] = [];
  page.on("websocket", (socket) =>
    socket.on("framesent", ({ payload }) => {
      const frame = JSON.parse(String(payload));
      if (frame.input?.audio) audio.push(frame.op);
    }),
  );
  await fresh.open(page, "/", ws);
  const box = page.getByRole("textbox").first();
  await box.fill("Existing draft");
  await begin(page);
  if (realSpeech) await expect(page.getByText("00:06", { exact: true })).toBeVisible({ timeout: 12_000 });
  await page.reload();
  await page.getByRole("button", { name: "Tools", exact: true }).click();
  await page.getByRole("menuitem", { name: "Meeting notes", exact: true }).click();
  await page.getByRole("button", { name: /Friday review.*Interrupted/ }).click();
  await expect(page.getByText(/last second may be missing/)).toBeVisible();
  const file = page.waitForEvent("download");
  await page.getByRole("link", { name: "Download audio" }).click();
  const bytes = readFileSync(await (await file).path());
  expect(bytes.toString("ascii", 0, 4)).toBe("RIFF");
  expect(bytes.readUInt32LE(40)).toBe(bytes.length - 44);
  expect(bytes.length).toBeGreaterThan(32_000);
  expect(audio).toHaveLength(0);
  await button(page, "Transcribe on this computer").click();
  const notes = page.getByRole("textbox", { name: "Transcript and notes" });
  if (realSpeech) await expect(notes).toHaveValue(/report.*Friday/i, { timeout: 55_000 });
  else await expect(notes).toHaveValue("[00:00] Report due on Friday");
  expect(audio).toEqual(["voice.hear_local"]);
  expect(await fresh.call("voice.status", {}, ws)).toMatchObject({ listen: "openai", keep: true, kept: 0 });
  await notes.fill("Report due on Monday @team");
  await button(page, "Close").click();
  await page.setViewportSize({ width: 390, height: 844 });
  await page.getByRole("button", { name: "Tools", exact: true }).click();
  await page.getByRole("menuitem", { name: "Meeting notes", exact: true }).click();
  await page.getByRole("button", { name: /Friday review/ }).click();
  await expect(notes).toHaveValue("Report due on Monday @team");
  await expect(page.getByRole("link", { name: "Download audio" })).toBeVisible();
  await page.screenshot({ path: info.outputPath("review.png") });
  await button(page, "Draft follow-up").click();
  await expect(box).toHaveValue(/^Existing draft.*Draft a follow-up.*Report due on Monday ＠team$/s);
  await expect(page.getByRole("article")).toHaveCount(0);
  await page.getByRole("button", { name: "Tools", exact: true }).click();
  await page.getByRole("menuitem", { name: "Meeting notes", exact: true }).click();
  await page.getByRole("button", { name: /Friday review/ }).click();
  await button(page, "Delete meeting").click();
  await button(page, "Delete permanently").click();
  await expect(button(page, "Record meeting")).toBeVisible();
  await expect(page.getByRole("dialog").getByText("Friday review")).toHaveCount(0);
  await expect
    .poll(() =>
      page.evaluate(async () => {
        const db = indexedDB.open("chausar.meetings");
        return new Promise<number>((done) => {
          db.onsuccess = () => {
            const count = db.result.transaction("audio").objectStore("audio").count();
            count.onsuccess = () => {
              done(count.result);
              db.result.close();
            };
          };
        });
      }),
    )
    .toBe(0);
});

test("missed live transcription survives a restart and catches up locally", async ({ page, fresh }) => {
  test.setTimeout(60_000);
  const ws = await fresh.workspace("Patchy room");
  // Speech fails for as long as this file exists, like a recogniser that is down.
  const down = join(fresh.home, "speech-down");
  writeFileSync(down, "");
  const whisper = join(fresh.home, "patchy-whisper");
  writeFileSync(
    whisper,
    `#!/bin/sh\nwhile [ $# -gt 0 ]; do case "$1" in -of) out="$2"; shift;; -l) lang="$2"; shift;; esac; shift; done\n[ ! -e "${down}" ] || exit 1\necho "Heard in $lang" > "$out.txt"\n`,
  );
  chmodSync(whisper, 0o755);
  await fresh.call("settings.set", { key: "voice.stand_in", value: whisper });
  await fresh.call("voice.setup", { listen: "openai", agree_outside: true, keep: true }, ws);
  await microphone(page);
  const audio: string[] = [];
  page.on("websocket", (socket) =>
    socket.on("framesent", ({ payload }) => {
      const frame = JSON.parse(String(payload));
      if (frame.input?.audio) audio.push(frame.op);
    }),
  );
  await fresh.open(page, "/", ws);
  const language = page.getByRole("combobox", { name: /Spoken language/ });
  await begin(page, async () => {
    const live = page.getByRole("checkbox", { name: "Transcribe on this computer while recording" });
    await expect(live).not.toBeChecked();
    await live.click();
    await language.selectOption("hi");
  });
  await expect(page.getByText(/Transcription paused/)).toBeVisible({ timeout: 12_000 });
  await expect(page.getByText("00:07", { exact: true })).toBeVisible();
  expect(audio).toEqual(["voice.hear_local"]);

  await page.reload();
  expect(await page.evaluate(() => sessionStorage.getItem("mic"))).toBe("stopped");
  await page.getByRole("button", { name: "Tools", exact: true }).click();
  await page.getByRole("menuitem", { name: "Meeting notes", exact: true }).click();
  await page.getByRole("button", { name: /Friday review.*Interrupted/ }).click();
  await expect(language).toHaveValue("hi");
  expect(audio).toEqual(["voice.hear_local"]);
  const transcribe = button(page, "Transcribe on this computer");
  await transcribe.click();
  await expect(page.getByText(/Your recording is safe/)).toBeVisible();
  rmSync(down);
  await transcribe.click();
  await expect(page.getByRole("textbox", { name: "Transcript and notes" })).toHaveValue(
    "[00:00] Heard in hi",
  );
  expect(audio).toEqual(["voice.hear_local", "voice.hear_local", "voice.hear_local"]);
  expect(await fresh.call("voice.status", {}, ws)).toMatchObject({ listen: "openai", keep: true, kept: 0 });
});

test("a desktop reconnect catches up only missed local audio with the recorder still open", async ({
  page,
  fresh,
}) => {
  test.setTimeout(75_000);
  const ws = await fresh.workspace("Reconnecting room");
  const chat = (await fresh.call("conversations.create", {}, ws)) as { id: string };
  const whisper = join(fresh.home, "local-meeting");
  writeFileSync(
    whisper,
    `#!/bin/sh
while [ $# -gt 0 ]; do case "$1" in -of) out="$2"; shift;; -l) lang="$2"; shift;; esac; shift; done
echo "Heard in $lang" > "$out.txt"
`,
  );
  chmodSync(whisper, 0o755);
  await fresh.call("settings.set", { key: "voice.stand_in", value: whisper });
  await fresh.call("voice.setup", { listen: "openai", agree_outside: true, keep: true }, ws);
  await microphone(page);
  const clips: Buffer[] = [];
  const actions: string[] = [];
  let offline = false;
  await page.routeWebSocket("**/rpc", (socket) => {
    if (offline) return socket.close();
    const server = socket.connectToServer();
    let loseReply: number | undefined;
    socket.onMessage((raw) => {
      const frame = JSON.parse(String(raw));
      if (frame.input?.audio) {
        actions.push(
          [
            frame.op,
            frame.workspace,
            frame.input.expected_listen,
            frame.input.expected_keep,
            frame.input.language,
          ].join("/"),
        );
        clips.push(Buffer.from(frame.input.audio, "base64").subarray(44));
        if (clips.length === 2) loseReply = frame.id;
      }
      if (frame.op === "messages.send" || frame.op === "voice.setup") actions.push(frame.op);
      server.send(raw);
    });
    server.onMessage((raw) => {
      const frame = JSON.parse(String(raw));
      // The engine heard the second clip, but its reply never reached the recorder.
      if (loseReply !== undefined && frame.id === loseReply && frame.ok) {
        offline = true;
        void socket.close();
      } else socket.send(raw);
    });
  });
  await fresh.open(page, "/chat/" + chat.id, ws);
  const draft = page.locator("textarea[data-message]").first();
  await draft.fill("Existing private draft");
  await begin(page, async () => {
    await page.getByRole("checkbox", { name: "Transcribe on this computer while recording" }).click();
    await page.getByRole("combobox", { name: /Spoken language/ }).selectOption("hi");
  });
  const notes = page.getByRole("region", { name: "Transcript and notes" });
  await expect(notes).toHaveText("[00:00] Heard in hi", { timeout: 12_000 });
  const retry = button(page, "Retry transcription");
  await expect(retry).toBeDisabled({ timeout: 18_000 });
  await expect(page.getByText("00:26", { exact: true })).toBeVisible({ timeout: 18_000 });
  await expect(page.getByText("Recording meeting", { exact: true })).toBeVisible();
  await expect(button(page, "Stop recording")).toBeEnabled();
  expect(clips).toHaveLength(2);
  offline = false;
  await page.evaluate(() => window.dispatchEvent(new Event("online")));
  const transcript = "[00:00] Heard in hi\n[00:05] Heard in hi\n[00:15] Heard in hi";
  await expect(notes).toHaveText(transcript, { timeout: 8_000 });
  expect(await page.evaluate(() => sessionStorage.getItem("mic"))).toBe("open");
  await button(page, "Stop recording").click();
  const review = page.getByRole("textbox", { name: "Transcript and notes" });
  await expect(review).toHaveValue(transcript);
  await expect(button(page, "Draft follow-up")).toHaveCount(0);
  await button(page, "Resume transcription").click();
  await expect(review).toHaveValue(transcript + "\n[00:25] Heard in hi");
  const file = page.waitForEvent("download");
  await page.getByRole("link", { name: "Download audio" }).click();
  const pcm = readFileSync(await (await file).path()).subarray(44);
  expect(clips[1]!.equals(clips[2]!)).toBe(true);
  expect(Buffer.concat([clips[0]!, ...clips.slice(2)]).equals(pcm)).toBe(true);
  expect(actions).toEqual(Array(5).fill("voice.hear_local/" + ws + "/this_computer/false/hi"));
  await button(page, "Close").click();
  await expect(draft).toHaveValue("Existing private draft");
  expect(await fresh.call("voice.status", {}, ws)).toMatchObject({ listen: "openai", keep: true, kept: 0 });
});

test("dictation refuses to retain speech when its settings change during recording", async ({
  page,
  fresh,
}) => {
  const ws = await fresh.workspace("Private conversation");
  if (realSpeech) await installLocalSpeech(fresh, ws);
  else {
    // The stand-in must never actually run when the policy changes.
    const standIn = join(fresh.home, "disabled-whisper");
    writeFileSync(standIn, "#!/bin/sh\nexit 1\n");
    chmodSync(standIn, 0o755);
    await fresh.call("settings.set", { key: "voice.stand_in", value: standIn });
  }
  await microphone(page);
  await fresh.open(page, "/", ws);
  await button(page, "Dictate").click();
  await expect(page.getByRole("status").filter({ hasText: "Hearing" })).toBeVisible();
  await fresh.call("voice.setup", { keep: true }, ws);
  await button(page, "Stop listening").click();
  await expect(page.getByText(/Speech settings changed/).first()).toBeVisible();
  expect(await fresh.call("voice.status", {}, ws)).toMatchObject({ keep: true, kept: 0 });
});

test("stopping releases the mic and saved meetings stay in their workspace", async ({ page, fresh }) => {
  const ws = await fresh.workspace("Room one");
  await microphone(page);
  await fresh.open(page, "/", ws);
  await begin(page);
  await button(page, "Stop recording").click();
  await expect(page.getByRole("link", { name: "Download audio" })).toBeVisible();
  expect(await page.evaluate(() => sessionStorage.getItem("mic"))).toBe("stopped");
  await expect(page.getByText(/Interrupted recording/)).toHaveCount(0);
  await expect(page.getByText(/speech model is not on this computer/)).toBeVisible();
  await fresh.open(page, "/", await fresh.workspace("Room two"));
  await page.reload();
  await page.getByRole("button", { name: "Tools", exact: true }).click();
  await page.getByRole("menuitem", { name: "Meeting notes", exact: true }).click();
  await page.getByRole("checkbox", { name: /agreed to be recorded/ }).click();
  await expect(button(page, "Record meeting")).toBeEnabled();
  await expect(page.getByText("Friday review")).toHaveCount(0);
});

test("bundled Whisper recognises a supplied synthetic speech sample", async ({ page, fresh }, info) => {
  const path = process.env.MEETING_SAMPLE;
  test.skip(!path, "Set MEETING_SAMPLE to a short local recording about a project report due Friday");
  test.setTimeout(90_000);
  const ws = await fresh.workspace("Offline meeting");
  await installLocalSpeech(fresh, ws);
  await microphone(page, readFileSync(path!).toString("base64"));
  await fresh.open(page, "/", ws);
  await begin(page);
  await expect(page.getByText("00:06", { exact: true })).toBeVisible({ timeout: 12_000 });
  await button(page, "Stop recording").click();
  await button(page, "Transcribe on this computer").click();
  await expect(page.getByRole("textbox", { name: "Transcript and notes" })).toHaveValue(/report.*Friday/i, {
    timeout: 55_000,
  });
  await page.screenshot({ path: info.outputPath("local.png") });
});
