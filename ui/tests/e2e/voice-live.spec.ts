/** The Rust live_voice tests exercise the actual provider socket separately.
 * Here we replace only the live audio service and the page microphone.
 * Messages still pass through the engine and its stand-in agent. */
import { test, expect, KEYS } from "./fixtures";
test.use({ launchOptions: { args: ["--mute-audio", "--autoplay-policy=no-user-gesture-required"] } });

test("live voice streams before the pause, sends only the final transcript and stops on interrupt", async ({
  fresh: app,
  page,
}, info) => {
  await app.call("providers.connect", { id: "openai", key: KEYS.good });
  const ws = await app.workspace("Live speech");
  await page.addInitScript(() => {
    const tracks: MediaStreamTrack[] = [];
    Object.defineProperty(window, "activeMic", { get: () => tracks.some((t) => t.readyState === "live") });
    navigator.mediaDevices.getUserMedia = async () => {
      const context = new AudioContext();
      const dest = context.createMediaStreamDestination();
      const source = context.createOscillator();
      source.connect(dest);
      source.start(context.currentTime + 0.35);
      source.stop(context.currentTime + 1.9);
      tracks.push(...dest.stream.getAudioTracks());
      return dest.stream;
    };
  });
  const sent: string[] = [];
  const readings: string[] = [];
  const turns = new Map<string, { id: number; text?: string }>();
  let uploads = 0;
  let interrupted = 0;
  let local = 0;
  await page.routeWebSocket("**/rpc", (socket) => {
    const server = socket.connectToServer();
    socket.onMessage((raw) => {
      const req = JSON.parse(raw.toString());
      const reply = (ok: unknown, id = req.id) => socket.send(JSON.stringify({ id, ok }));
      if (req.op === "voice.live_status") return reply({ connected: true, voices: ["marin", "cedar"] });
      if (req.op === "voice.live") {
        const { id, read } = req.input;
        if (read) readings.push(read.voice);
        turns.set(id, { id: req.id, text: read?.text });
        return;
      }
      if (req.op === "voice.live_frames") {
        const { id, audio, commit, stop } = req.input;
        const turn = turns.get(id)!;
        const empty = { ready: true, stopped: false, transcript: "", audio: "" };
        if (stop) {
          interrupted++;
          reply({ ...empty, stopped: true }, turn.id);
          turns.delete(id);
          return reply({ ...empty, stopped: true });
        }
        if (turn.text)
          return reply({ ...empty, transcript: turn.text, audio: Buffer.alloc(4800).toString("base64") });
        if (audio) uploads++;
        if (commit) {
          reply({ ...empty, transcript: "Show the next task." }, turn.id);
          turns.delete(id);
        }
        return reply({ ...empty, transcript: "Temporary words" });
      }
      if (req.op === "messages.send") sent.push(req.input.text);
      if (req.op?.startsWith("voice.hear")) local++;
      server.send(raw);
    });
  });
  await app.open(page, "/", ws);
  const button = (name: string) => page.getByRole("button", { name, exact: true });
  const box = page.getByRole("textbox").first();
  await box.fill("Unsent note");
  await button("Voice mode").click();
  const modal = page.getByRole("dialog", { name: "Voice mode" });
  await button("Audio settings").press("Enter");
  await expect(modal).toContainText("Sends speech and replies to OpenAI");
  await button("Use for this call").click();
  await modal.getByText("Voices by agent").click();
  const voice = modal.getByRole("combobox", { name: "Chausar" });
  await voice.selectOption("cedar");
  expect(turns.size).toBe(0);
  await page.screenshot({ path: info.outputPath("live-settings.png"), animations: "disabled" });
  await button("Back to call").press("Enter");
  await expect(modal).toContainText("Sends speech and replies to OpenAI");
  await expect(modal.getByText("OpenAI live audio")).toBeVisible();
  await expect(modal.getByText(/US\$0.017/)).toHaveCount(1);
  await expect(modal).toContainText("Chausar does not save this audio.");
  await page.screenshot({ path: info.outputPath("live-ready.png"), animations: "disabled" });
  await button("Start talking").click();
  await expect(modal).toContainText("Temporary words");
  await expect(modal.getByText("OpenAI live audio")).toBeVisible();
  expect(sent).toEqual([]);
  await expect(modal.getByRole("status")).toHaveText("Speaking", { timeout: 20_000 });
  expect(sent).toEqual(["Show the next task."]);
  expect(readings).toEqual(["cedar"]);
  expect(uploads).toBeGreaterThan(1);
  expect(local).toBe(0);
  await button("Interrupt").click();
  await expect.poll(() => interrupted).toBe(1);
  await expect(button("Resume reading")).toBeVisible();
  expect(readings).toEqual(["cedar"]);
  await button("Resume reading").click();
  await expect(modal.getByRole("status")).toHaveText("Speaking");
  expect(readings).toEqual(["cedar", "cedar"]);
  await button("End").click();
  await expect.poll(() => interrupted).toBe(2);
  await expect
    .poll(() => page.evaluate(() => (window as Window & { activeMic?: boolean }).activeMic))
    .toBe(false);
  await expect(box).toHaveValue("Unsent note");
  await button("Voice mode").click();
  await button("Audio settings").click();
  await expect(button("Use for this call")).toHaveAttribute("aria-pressed", "false");
  await button("Use for this call").click();
  await modal.getByText("Voices by agent").click();
  await expect(voice).toHaveValue("cedar");
  await button("Start talking").click();
  await expect(modal).toContainText("Temporary words");
  await expect(modal.getByText("OpenAI live audio")).toBeVisible();
  await page.keyboard.press("Escape");
  await expect.poll(() => interrupted).toBe(3);
  expect(turns.size).toBe(0);
  expect(sent).toEqual(["Show the next task."]);
});
