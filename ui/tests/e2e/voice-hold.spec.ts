import type { Page } from "@playwright/test";
import { expect, test, type Stage } from "./fixtures";

test.use({ launchOptions: { args: ["--mute-audio", "--autoplay-policy=no-user-gesture-required"] } });

async function studio(page: Page, app: Stage, englishOnly = false) {
  const ws = await app.workspace("Voice controls");
  await page.addInitScript(() => {
    const tracks: MediaStreamTrack[] = [];
    const attempts: string[] = [];
    Object.defineProperty(window, "micState", {
      get: () => ({ attempts, open: tracks.filter((t) => t.readyState === "live").length }),
    });
    navigator.mediaDevices.enumerateDevices = async () =>
      ["external", "blocked", "missing", "quiet", "slow"].map((deviceId) => ({
        deviceId,
        label: deviceId,
        kind: "audioinput" as const,
        groupId: "",
        toJSON: () => ({}),
      }));
    navigator.mediaDevices.getUserMedia = async (options) => {
      const constraint = (options?.audio as MediaTrackConstraints | undefined)?.deviceId as
        { exact?: string } | undefined;
      const id = constraint?.exact ?? "default";
      attempts.push(id);
      if (id === "blocked") throw new DOMException("Permission refused", "NotAllowedError");
      if (id === "missing") throw new DOMException("Disconnected", "OverconstrainedError");
      if (id === "slow") await new Promise((r) => setTimeout(r, 500));
      const ctx = new AudioContext();
      const dest = ctx.createMediaStreamDestination();
      tracks.push(...dest.stream.getAudioTracks());
      if (id !== "quiet") {
        const source = ctx.createOscillator();
        source.connect(dest);
        source.start(ctx.currentTime + 0.1);
        source.stop(ctx.currentTime + 0.8);
      }
      return dest.stream;
    };
  });
  const requests: string[] = [];
  const said: string[] = [];
  const languages: string[] = [];
  let stream: number | undefined;
  await page.routeWebSocket("**/rpc", (socket) => {
    const server = socket.connectToServer();
    socket.onMessage((raw) => {
      const req = JSON.parse(raw.toString());
      const reply = (ok: unknown, id = req.id) => socket.send(JSON.stringify({ id, ok }));
      if (req.op === "voice.local_status" || req.op === "voice.status")
        return reply({
          ready: true,
          hindi: req.op === "voice.status" || !englishOnly,
          missing: [],
          keep: false,
          kept: 0,
          listen: englishOnly && req.op === "voice.status" ? "openai" : "this_computer",
        });
      if (req.op === "voice.live_status") return reply({ connected: true, voices: ["marin"] });
      if (req.op?.startsWith("voice.") || req.op === "messages.send") requests.push(req.op);
      if (req.op?.startsWith("voice.hear")) languages.push(req.input.language);
      if (req.op?.startsWith("voice.hear"))
        return reply({ text: "One complete turn", listen: "this_computer", seconds: 1, ms: 12 });
      if (req.op === "voice.live") {
        stream = req.id;
        return;
      }
      if (req.op === "voice.live_frames") {
        const frame = { ready: true, stopped: false, transcript: "", audio: "" };
        if (req.input.commit) reply({ ...frame, transcript: "Live turn." }, stream);
        return reply(frame);
      }
      if (req.op === "messages.send") said.push(req.input.text);
      server.send(raw);
    });
  });
  await app.open(page, "/", ws);
  const state = () =>
    page.evaluate(() => (window as unknown as { micState: { attempts: string[]; open: number } }).micState);
  const open = () => state().then((s) => s.open);
  const button = (name: string) => page.getByRole("button", { name, exact: true });
  const dialog = page.getByRole("dialog", { name: "Voice mode" });
  await button("Voice mode").click();
  await expect(button("Start talking")).toBeVisible();
  const hold = button("Hold to talk");
  const selectHold = () => dialog.getByRole("radio", { name: "Hold to talk" }).click();
  const input = dialog.getByRole("combobox", { name: "Microphone", exact: true });
  const hearing = () => expect(dialog.getByRole("status")).toHaveText("Hearing you");
  return { requests, said, state, open, button, dialog, hold, selectHold, input, hearing, languages };
}

test("choose and test a microphone privately, remember timing, and handle permission errors", async ({
  app,
  page,
}, info) => {
  const { button, dialog, input, state, open, requests } = await studio(page, app);
  expect((await state()).attempts).toEqual([]);
  const pause = dialog.getByRole("combobox", { name: "Pause" });
  const speed = dialog.getByRole("combobox", { name: "Next reply" });
  await pause.selectOption("2500");
  await speed.selectOption("1.5");
  await input.selectOption("external");
  await button("Test mic").click();
  await expect(dialog.getByText("Sound detected.", { exact: true })).toBeVisible();
  expect((await state()).attempts).toEqual(["external"]);
  await expect(button("Start talking")).toBeDisabled();
  await page.screenshot({ path: info.outputPath("levels.png") });
  await button("Stop test").click();
  await expect.poll(open).toBe(0);
  await page.keyboard.press("Escape");
  await page.setViewportSize({ width: 390, height: 844 });
  await button("Voice mode").click();
  await expect(input).toHaveValue("external");
  await expect(pause).toHaveValue("2500");
  await expect(speed).toHaveValue("1.5");
  await page.screenshot({ path: info.outputPath("phone.png") });
  expect(await dialog.evaluate((d) => d.scrollWidth <= d.clientWidth)).toBe(true);
  for (const [device, message] of [
    ["blocked", "The microphone is not allowed."],
    ["missing", "Selected microphone unavailable."],
  ] as const) {
    await input.selectOption(device);
    await button("Test mic").click();
    await expect(dialog).toContainText(message);
    await expect.poll(open).toBe(0);
  }
  await input.selectOption("quiet");
  await button("Test mic").click();
  await expect(dialog).toContainText("No microphone signal.", { timeout: 12000 });
  await expect.poll(open).toBe(0);
  expect(requests).toEqual([]);
});

test("hold across a long pause and release on the same button to submit once", async ({
  app,
  page,
}, info) => {
  const { button, dialog, hold, selectHold, said, open, requests, hearing } = await studio(page, app);
  await selectHold();
  await hold.hover();
  await page.mouse.down();
  await hearing();
  await page.waitForTimeout(1900);
  expect(requests).toEqual([]);
  await page.screenshot({ path: info.outputPath("held.png") });
  await page.mouse.up();
  await expect.poll(() => said).toEqual(["One complete turn"]);
  expect(requests.filter((op) => op.startsWith("voice.hear"))).toEqual(["voice.hear_local"]);
  await expect.poll(open).toBe(0);
  await button("End").click();
  await button("Voice mode").click();
  await expect(dialog.getByRole("radio", { name: "Hold to talk" })).toHaveAttribute("aria-checked", "true");
  await hold.focus();
  await page.keyboard.down("Space");
  await hearing();
  await page.keyboard.up("Space");
  await expect.poll(() => said).toEqual(["One complete turn", "One complete turn"]);
  await expect.poll(open).toBe(0);
});

test("leaving the button or window cancels before even a live service can receive audio", async ({
  app,
  page,
}) => {
  const { button, hold, selectHold, said, open, requests, hearing } = await studio(page, app);
  await button("Use for this call").click();
  await selectHold();
  await button("Read aloud").click();
  await hold.hover();
  await page.mouse.down();
  await hearing();
  await button("End").hover({ force: true });
  await page.mouse.up();
  await expect.poll(open).toBe(0);
  for (const cancel of [
    () => button("End").focus(),
    () =>
      page.evaluate(() => {
        window.dispatchEvent(new Event("blur"));
      }),
  ]) {
    await hold.focus();
    await page.keyboard.down("Space");
    await hearing();
    await cancel();
    await page.keyboard.up("Space");
    await expect.poll(open).toBe(0);
  }
  expect(requests).toEqual([]);
  await hold.focus();
  await page.keyboard.down("Enter");
  await hearing();
  expect(requests).toEqual([]);
  await page.keyboard.up("Enter");
  await expect.poll(() => said).toEqual(["Live turn."]);
  expect(requests.filter((op) => op === "voice.live")).toHaveLength(1);
  await expect.poll(open).toBe(0);
});

test("a delayed microphone cannot resume after release or closing during a test", async ({ app, page }) => {
  const { button, hold, selectHold, input, state, open, requests } = await studio(page, app);
  await input.selectOption("slow");
  await selectHold();
  await hold.click();
  await expect.poll(() => state().then((s) => s.attempts)).toEqual(["slow"]);
  await page.waitForTimeout(750);
  await expect.poll(open).toBe(0);
  await button("Change audio").click();
  await button("Test mic").click();
  await page.keyboard.press("Escape");
  await page.waitForTimeout(750);
  await expect.poll(open).toBe(0);
  expect(requests).toEqual([]);
});

test("hands-free mode waits for the chosen pause and captures the chosen microphone", async ({
  app,
  page,
}) => {
  const { button, dialog, hearing, input, requests, said, state } = await studio(page, app);
  await input.selectOption("external");
  await dialog.getByRole("combobox", { name: "Pause" }).selectOption("4000");
  await button("Start talking").click();
  await hearing();
  expect((await state()).attempts).toEqual(["external"]);
  // The fake microphone stops at 0.8s. Even after the default 0.9s
  // silence would have sent, the selected four-second pause must still hold.
  await page.waitForTimeout(2300);
  expect(requests).toEqual([]);
  await expect.poll(() => requests, { timeout: 7000 }).toContain("voice.hear_local");
  await button("End").click();
  expect(said).toEqual([]);
});

test("talk key is call-only and Hindi speech is independent of the app language", async ({
  page,
  app,
}, info) => {
  const { button, dialog, selectHold, hold, hearing, said, open, languages, requests, state, input } =
    await studio(page, app);
  await selectHold();
  const key = dialog.getByRole("combobox", { name: "Talk key" });
  const language = dialog.getByRole("combobox", { name: "Dictation language" });
  await language.selectOption("hi");
  await key.selectOption("V");
  await expect(hold).toBeFocused();
  await expect(hold).toHaveAttribute("aria-keyshortcuts", /V/);
  await expect(dialog).toContainText("Release to send.");
  await page.screenshot({ path: info.outputPath("shortcut.png") });
  await input.focus();
  await page.keyboard.press("v");
  await hold.focus();
  await page.keyboard.press("Shift+V");
  expect((await state()).attempts).toEqual([]);
  await button("Read aloud").focus();
  await page.keyboard.down("v");
  await hearing();
  await page.keyboard.down("v");
  await page.keyboard.up("v");
  await expect.poll(() => said).toEqual(["One complete turn"]);
  expect(languages).toEqual(["hi"]);
  expect(requests.filter((op) => op.startsWith("voice.hear"))).toEqual(["voice.hear_local"]);
  await expect.poll(open).toBe(0);
  await hold.focus();
  await page.keyboard.down("v");
  await hearing();
  await page.evaluate(() => window.dispatchEvent(new Event("blur")));
  await page.keyboard.up("v");
  await expect.poll(open).toBe(0);
  expect(languages).toEqual(["hi"]);
  await button("End").click();
  await button("Voice mode").click();
  await expect(key).toHaveValue("");
  await expect(language).toHaveValue("hi");
  await hold.focus();
  await page.keyboard.press("v");
  expect((await state()).attempts).toHaveLength(2);
});

test("an unsupported language never picks a paid service automatically", async ({ page, app }) => {
  const { dialog, selectHold, hold, state, requests } = await studio(page, app, true);
  await selectHold();
  const language = dialog.getByRole("combobox", { name: "Dictation language" });
  await language.selectOption("hi");
  await expect(hold).toHaveCount(0);
  await expect(dialog).toContainText("This speech model supports English only.");
  const service = dialog.getByRole("checkbox", { name: "Use OpenAI for this call" });
  await expect(service).not.toBeChecked();
  await service.check();
  await expect(hold).toBeVisible();
  await service.uncheck();
  await expect(hold).toHaveCount(0);
  await language.selectOption("en");
  await expect(hold).toBeVisible();
  expect((await state()).attempts).toEqual([]);
  expect(requests).toEqual([]);
});
