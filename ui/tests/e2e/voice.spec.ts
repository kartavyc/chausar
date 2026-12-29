/**
 * Speaking to Chausar and sources under answers, against the real engine.
 *
 * The microphone is a stand-in in the page, playing a recording made with the system's own `say`
 * (VOICE_WAV, made by docs/handover/voice.md's recipe). No real microphone is opened. Speech is
 * written down by a stand-in in development. Set VOICE_LOCAL_MODEL to exercise packaged Whisper
 * with an English sample saying "Please send the long list."
 * Pictures go to VOICE_OUT when it is set.
 *
 *   VOICE_WAV=/path/fake-mic.wav VOICE_OUT=docs/verification/voice npx playwright test voice
 */
import { chmodSync, existsSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import AxeBuilder from "@axe-core/playwright";
import type { Page } from "@playwright/test";
import { expect, test, KEYS, type Stage, sendFromHome } from "./fixtures";
import { installLocalSpeech, realSpeech } from "./local-speech";

const wav = process.env.VOICE_WAV ?? "";
const out = process.env.VOICE_OUT;
test.skip(!existsSync(wav), "Set VOICE_WAV to a recording for the fake microphone");
test.beforeEach(async ({ fresh }) => {
  await fresh.call("providers.connect", { id: "openai", key: KEYS.good });
});
test.use({ launchOptions: { args: ["--mute-audio", "--autoplay-policy=no-user-gesture-required"] } });

/**
 * The page's microphone plays the recording instead. Chromium's own fake microphone is not used:
 * on macOS it still asks the system for the real one, and that question is the owner's to answer.
 */
async function fakeMicrophone(page: Page) {
  const audio = readFileSync(wav).toString("base64");
  await page.addInitScript((b64) => {
    const tracks: MediaStreamTrack[] = [];
    Object.defineProperty(window, "liveInputs", {
      get: () => tracks.filter((track) => track.readyState === "live").length,
    });
    navigator.mediaDevices.getUserMedia = async () => {
      const ctx = new AudioContext();
      const bytes = Uint8Array.from(atob(b64), (c) => c.charCodeAt(0));
      const buf = await ctx.decodeAudioData(bytes.buffer);
      const src = ctx.createBufferSource();
      src.buffer = buf;
      src.loop = true;
      const dest = ctx.createMediaStreamDestination();
      src.connect(dest);
      src.start();
      tracks.push(...dest.stream.getAudioTracks());
      return dest.stream;
    };
  }, audio);
}

/**
 * The test browser has no voices, so a stand-in speaks: it starts after 120 ms and each sentence
 * takes 400 ms (both made up). Nothing is heard. The real time to the first word is not measured.
 */
async function fakeVoice(page: Page) {
  await page.addInitScript(() => {
    type U = { text: string; lang: string; voice: unknown; onstart?: () => void; onend?: () => void };
    const queue: U[] = [];
    let now: { u: U; t: ReturnType<typeof setTimeout> } | null = null;
    const next = () => {
      const u = queue.shift();
      if (!u) return void (now = null);
      now = {
        u,
        t: setTimeout(() => {
          u.onstart?.();
          now!.t = setTimeout(() => {
            now = null;
            u.onend?.();
            next();
          }, 400);
        }, 120),
      };
    };
    const voice = {
      name: "Stand-in",
      lang: "en-IN",
      localService: true,
      default: true,
      voiceURI: "stand-in",
    };
    Object.defineProperty(window, "SpeechSynthesisUtterance", {
      value: class {
        lang = "";
        voice: unknown = null;
        constructor(public text: string) {}
      },
    });
    Object.defineProperty(window, "speechSynthesis", {
      value: {
        getVoices: () => [voice, { ...voice, name: "Stand-in Hindi", lang: "hi-IN" }],
        speak: (u: U) => {
          queue.push(u);
          if (!now) next();
        },
        cancel: () => {
          queue.length = 0;
          if (now) {
            clearTimeout(now.t);
            const u = now.u;
            now = null;
            u.onend?.();
          }
        },
        addEventListener: () => {},
        removeEventListener: () => {},
      },
    });
  });
}

async function prepareSpeech(app: Stage, ws: string) {
  if (realSpeech) return installLocalSpeech(app, ws);
  await app.call("settings.set", {
    key: "voice.stand_in",
    value: standIn(app.home, "Please send the long list."),
  });
}

/** Stands in for whisper-cli: checks it got a recording and writes fixed words. */
function standIn(home: string, words: string) {
  const p = join(home, "stand-in-whisper");
  writeFileSync(
    p,
    `#!/bin/sh\nout=''; wav=''\nwhile [ $# -gt 0 ]; do case "$1" in -of) out="$2"; shift;; -f) wav="$2"; shift;; esac; shift; done\n[ -s "$wav" ] || exit 3\necho '${words}' > "$out.txt"\n`,
  );
  chmodSync(p, 0o755);
  return p;
}

async function picture(page: Page, name: string) {
  if (!out) return;
  for (const [w, h] of [
    [1440, 900],
    [390, 844],
  ] as const) {
    await page.setViewportSize({ width: w, height: h });
    await page.waitForTimeout(400);
    await page.screenshot({ path: join(out, `${name}-${w}.png`) });
  }
  await page.setViewportSize({ width: 1440, height: 900 });
}
async function axe(page: Page) {
  const { violations } = await new AxeBuilder({ page }).withTags(["wcag2a", "wcag2aa", "wcag22aa"]).analyze();
  return violations.map((v) => `${v.id}: ${v.nodes.map((n) => n.target.join(" ")).join(" | ")}`);
}

test("the microphone explains which local speech component is missing", async ({ page, fresh: app }) => {
  const ws = await app.workspace("Meera Textiles setup");
  await app.call("settings.set", { key: "voice.stand_in", value: null });
  await app.open(page, "/", ws);
  await page.getByRole("button", { name: "Dictate" }).click();
  const setup = page.getByRole("dialog", { name: "Speaking to Chausar" });
  await expect(setup).toContainText(
    realSpeech ? "The speech model is not on this computer yet." : "is not installed",
  );
  await expect(setup).toContainText("MIT licence");
  // OpenAI is only ever chosen after reading where the voice goes and what it costs.
  await setup.getByRole("radio", { name: "OpenAI" }).click();
  await expect(setup).toContainText("Your voice is sent to OpenAI");
  await expect(setup.getByRole("button", { name: "Send my voice to OpenAI" })).toBeVisible();
  expect(await axe(page)).toEqual([]);
  await picture(page, "setup-missing");
  await setup.getByRole("button", { name: "Cancel" }).click();
  expect(((await app.call("voice.status", {}, ws)) as { listen: string }).listen).toBe("this_computer");
});

test("the microphone waits for its privacy settings before accepting a click", async ({ page, fresh }) => {
  const ws = await fresh.workspace("Private voice setup");
  const held: (() => void)[] = [];
  let delay = true;
  await page.routeWebSocket("**/rpc", (socket) => {
    const server = socket.connectToServer();
    socket.onMessage((message) => {
      if (delay && JSON.parse(String(message)).op === "voice.status") held.push(() => server.send(message));
      else server.send(message);
    });
  });
  await fresh.open(page, "/", ws);
  const mic = page.getByRole("button", { name: "Dictate" });
  await expect.poll(() => held.length).toBeGreaterThan(0);
  await expect(mic).toBeDisabled();
  delay = false;
  for (const release of held) release();
  await expect(mic).toBeEnabled();
  await mic.click();
  await expect(page.getByRole("dialog", { name: "Speaking to Chausar" })).toBeVisible();
});

test("said words land in the box, to correct before sending", async ({ page, fresh: app }) => {
  const ws = await app.workspace("Meera Textiles");
  await prepareSpeech(app, ws);
  expect(((await app.call("voice.status", {}, ws)) as { ready: boolean }).ready).toBe(true);
  await fakeMicrophone(page);
  await app.open(page, "/", ws);
  await page.emulateMedia({ reducedMotion: "reduce" });
  const box = page.getByRole("textbox").first();
  await page.getByRole("button", { name: "Dictate" }).click();

  await expect(page.getByRole("status").filter({ hasText: "Listening" })).toBeVisible();
  await expect(page.getByRole("button", { name: /^Stop( listening)?$/ })).toHaveCount(1);
  await picture(page, "dictating");
  await expect(box).toHaveValue(
    realSpeech ? /^please send the long list[.!]?$/i : "Please send the long list.",
    { timeout: 20_000 },
  );
  // Nothing was sent: the person corrects it first.
  await expect(page.getByRole("article")).toHaveCount(0);
  const send = page.getByRole("button", { name: "Send", exact: true });
  await expect(send).toBeDisabled();
  await box.press("Enter");
  await expect(page.getByRole("article")).toHaveCount(0);
  await expect(page.getByText("Stop listening before sending.")).toBeVisible();
  await page.getByRole("button", { name: "Stop listening" }).click();
  await expect(send).toBeEnabled();
  const times = await page.evaluate(
    () => (window as { chausarVoiceTimes?: { heard: number[] } }).chausarVoiceTimes,
  );
  console.log(`end of speech to text in the box: ${JSON.stringify(times?.heard)} ms`);
});

test("talking: answers are read aloud, the person cuts in, and the agent hears what was not said", async ({
  page,
  fresh: app,
}) => {
  test.setTimeout(120_000);
  const ws = await app.workspace("Meera Textiles talk");
  await prepareSpeech(app, ws);
  await fakeMicrophone(page);
  await fakeVoice(page);
  await app.open(page, "/", ws);
  await sendFromHome(page, "Hello");
  await expect(page.getByRole("article", { name: "Chausar said" }).first()).toContainText("short answer");
  await page.waitForTimeout(500);
  await page.getByRole("button", { name: "Voice mode" }).click();
  await page.getByRole("button", { name: "Start talking" }).click();
  await expect(page.getByRole("status").filter({ hasText: /Listening|Hearing/ })).toBeVisible();
  // The spoken request is sent, and the long answer starts being read.
  await expect(page.getByRole("status").filter({ hasText: "Speaking" })).toBeVisible({ timeout: 40_000 });
  await picture(page, "talking");
  // The recording plays again: the person speaks over the answer, and it stops at once.
  await expect(page.getByRole("status").filter({ hasText: "Speaking" })).toBeHidden({ timeout: 30_000 });
  const conv = new URL(page.url()).pathname.split("/").pop() ?? "";
  await expect
    .poll(
      async () => {
        const all = (await app.call("messages.list", { conversation_id: conv }, ws)) as {
          sender: { kind: string };
          parts: { type: string; text?: string }[];
        }[];
        return all.some((m) => m.parts.some((p) => p.text?.includes("The rest was not said aloud")));
      },
      { timeout: 30_000 },
    )
    .toBe(true);
  const times = await page.evaluate(
    () => (window as { chausarVoiceTimes?: { heard: number[]; spoke: number[] } }).chausarVoiceTimes,
  );
  console.log(
    `end of speech to text: ${JSON.stringify(times?.heard)} ms; end of speech to first spoken word: ${JSON.stringify(times?.spoke)} ms`,
  );
  await page.getByRole("button", { name: "End", exact: true }).click();
  await expect(page.getByRole("status").filter({ hasText: /Listening|Speaking/ })).toBeHidden();
});

test("Home voice mode sends speech only, keeps the draft and releases the microphone", async ({
  page,
  fresh: app,
}) => {
  test.setTimeout(100_000);
  const ws = await app.workspace("Spoken work");
  await prepareSpeech(app, ws);
  await app.call("voice.setup", { listen: "openai", agree_outside: true, keep: true }, ws);
  await fakeMicrophone(page);
  await fakeVoice(page);
  await page.emulateMedia({ reducedMotion: "no-preference" });
  const audio: string[] = [];
  const rooms: string[] = [];
  page.on("websocket", (socket) =>
    socket.on("framesent", ({ payload }) => {
      const frame = JSON.parse(String(payload));
      if (frame.input?.audio) audio.push(frame.op);
      if (frame.op === "messages.send") rooms.push(frame.input.conversation_id);
    }),
  );
  await app.open(page, "/", ws);
  const box = page.getByRole("textbox").first();
  await box.fill("Private typed draft");
  const button = (name: string) => page.getByRole("button", { name, exact: true });
  const inputs = () => page.evaluate(() => (window as Window & { liveInputs?: number }).liveInputs);
  await button("Voice mode").click();
  const dialog = page.getByRole("dialog", { name: "Voice mode" });
  await expect(dialog).toContainText("Recordings are discarded.");
  await expect(dialog.getByRole("checkbox")).not.toBeChecked();
  await expect.poll(inputs).toBe(0);
  await picture(page, "voice-home");
  expect(await axe(page), "voice ready").toEqual([]);
  await dialog.getByRole("combobox", { name: "Next reply" }).selectOption("1.25");
  await button("Start talking").click();
  await expect.poll(inputs).toBe(1);
  await expect(dialog.getByRole("status")).toHaveText("Hearing you", { timeout: 20_000 });
  await picture(page, "voice-signal");
  await expect(dialog.getByRole("region", { name: "Transcript" })).toContainText(
    /please send the long list/i,
    { timeout: 40_000 },
  );
  await expect(dialog).not.toContainText("Private typed draft");
  await expect(button("Interrupt")).toBeVisible({ timeout: 30_000 });
  await page.keyboard.press("Alt+m");
  await expect.poll(inputs).toBe(0);
  await button("Interrupt").click();
  await expect(dialog.getByRole("status")).toHaveText("Microphone off");
  expect(await axe(page), "voice muted").toEqual([]);
  await button("Unmute").click();
  await expect.poll(inputs).toBe(1);
  await expect.poll(() => rooms.length, { timeout: 35_000 }).toBeGreaterThanOrEqual(2);
  expect(new Set(rooms).size).toBe(1);
  expect(new Set(audio)).toEqual(new Set(["voice.hear_local"]));
  expect(await app.call("voice.status", {}, ws)).toMatchObject({ listen: "openai", keep: true, kept: 0 });
  await page.keyboard.press("Escape");
  await expect(dialog).toBeHidden();
  await expect.poll(inputs).toBe(0);
  await expect(box).toHaveValue("Private typed draft");
});

test("an answer shows the sources its work really opened", async ({ page, fresh: app }) => {
  const ws = await app.workspace("Meera Textiles sources");
  await app.call(
    "files.write",
    { path: "note.txt", text: "May invoice for Meera Textiles: 42,000 rupees." },
    ws,
  );
  await app.open(page, "/", ws);
  await sendFromHome(page, "Please look at my files");
  const said = page.getByRole("article", { name: "Chausar said" });
  const line = said.getByRole("button", { name: "1 source" });
  await expect(line).toBeVisible({ timeout: 20_000 });
  await line.focus();
  await page.keyboard.press("Enter");
  await expect(said.getByRole("listitem").filter({ hasText: "note.txt" })).toBeVisible();
  expect(await axe(page)).toEqual([]);
  await picture(page, "sources");
});

for (const language of ["en", "hi"] as const)
  for (const colorScheme of ["light", "dark"] as const)
    test(`how it looks, ${language} ${colorScheme}`, async ({ page, fresh: app }) => {
      test.skip(!out, "Set VOICE_OUT to take pictures");
      const ws = await app.workspace(`Kaveri ${language} ${colorScheme}`);
      await app.call("files.write", { path: "note.txt", text: "May invoice for Meera Textiles." }, ws);
      await app.call("settings.set", { key: "voice.stand_in", value: null });
      await page.emulateMedia({ colorScheme, reducedMotion: "reduce" });
      await fakeMicrophone(page);
      await page.addInitScript((l) => {
        const prefs = JSON.parse(localStorage.getItem("chausar.prefs") ?? "{}") as object;
        localStorage.setItem("chausar.prefs", JSON.stringify({ ...prefs, language: l }));
      }, language);
      await app.open(page, "/", ws);
      const tag = `${language}-${colorScheme}`;
      // Sources, opened with the keyboard.
      await sendFromHome(page, "Please look at my files");
      const line = page
        .getByRole("article")
        .getByRole("button", { expanded: false })
        .filter({ hasText: /1/ })
        .last();
      await expect(line).toBeVisible({ timeout: 20_000 });
      await line.focus();
      await page.keyboard.press("Enter");
      await expect(
        page.getByRole("article").getByRole("listitem").filter({ hasText: "note.txt" }),
      ).toBeVisible();
      expect(await axe(page), "sources").toEqual([]);
      await picture(page, `sources-${tag}`);
      const mode = page.getByRole("button", { name: language === "hi" ? "वॉइस मोड" : "Voice mode" });
      await mode.focus();
      await page.keyboard.press("Enter");
      await expect(page.getByRole("dialog")).toBeVisible();
      expect(await axe(page), "voice setup").toEqual([]);
      await picture(page, "voice-setup-" + tag);
      await page.keyboard.press("Escape");
      await expect(mode).toBeFocused();
      // The setup, from the microphone, with the keyboard.
      const mic = page.getByRole("button", {
        name: language === "hi" ? "बोलकर लिखें" : "Dictate",
        exact: true,
      });
      await expect(mic).toBeEnabled();
      await mic.focus();
      await page.keyboard.press("Enter");
      await expect(page.getByRole("dialog")).toBeVisible();
      expect(await axe(page), "setup").toEqual([]);
      await picture(page, `setup-${tag}`);
      await page.keyboard.press("Escape");
      await expect(mic).toBeFocused();
      // Listening.
      await prepareSpeech(app, ws);
      await page.reload();
      await page.waitForTimeout(500);
      await page.getByRole("button", { name: language === "hi" ? "बोलकर लिखें" : "Dictate" }).click();
      if (realSpeech && language === "hi") {
        const dialog = page.getByRole("dialog");
        await expect(dialog).toContainText("सिर्फ़ अंग्रेज़ी समझता है");
        await expect(dialog.getByRole("radio", { name: "OpenAI" })).toHaveAttribute("aria-checked", "false");
        expect(((await app.call("voice.status", {}, ws)) as { listen: string }).listen).toBe("this_computer");
        expect(await axe(page), "Hindi setup").toEqual([]);
        await picture(page, `english-only-${tag}`);
        return;
      }
      await expect(page.getByRole("status").last()).toBeVisible();
      expect(await axe(page), "listening").toEqual([]);
      await picture(page, `listening-${tag}`);
    });
