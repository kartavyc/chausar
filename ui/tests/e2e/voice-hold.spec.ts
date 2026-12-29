import type { Page } from "@playwright/test";
import { expect, test, type Stage } from "./fixtures";

test.use({ launchOptions: { args: ["--mute-audio", "--autoplay-policy=no-user-gesture-required"] } });

async function studio(page: Page, app: Stage, englishOnly = false, hindi = false) {
  const ws = await app.workspace("Voice controls");
  const lead = (await app.call("agents.lead", {}, ws)) as { id: string };
  await page.addInitScript((hi) => {
    if (hi) {
      const prefs = JSON.parse(localStorage.getItem("chausar.prefs") ?? "{}");
      localStorage.setItem("chausar.prefs", JSON.stringify({ ...prefs, language: "hi" }));
    }
    Object.defineProperty(window, "SpeechSynthesisUtterance", {
      value: class {
        constructor(public text: string) {}
      },
    });
    let sample: SpeechSynthesisUtterance | undefined;
    Object.defineProperty(window, "speechSynthesis", {
      value: {
        getVoices: () =>
          ["en-IN", "hi-IN"].map((lang) => ({ lang, name: "Test", voiceURI: lang, localService: true })),
        speak: (u: SpeechSynthesisUtterance) => {
          sample = u;
          u.onstart?.({} as SpeechSynthesisEvent);
        },
        cancel: () => {
          sample?.onend?.({} as SpeechSynthesisEvent);
          sample = undefined;
        },
        addEventListener: () => {},
        removeEventListener: () => {},
      },
    });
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
      for (const track of dest.stream.getAudioTracks()) {
        Object.defineProperty(track, "label", { value: id === "quiet" ? "Desk microphone" : id });
        tracks.push(track);
      }
      if (id !== "quiet") {
        const source = ctx.createOscillator();
        source.connect(dest);
        source.start(ctx.currentTime + 0.1);
        source.stop(ctx.currentTime + 0.8);
      }
      return dest.stream;
    };
  }, hindi);
  const requests: string[] = [];
  const said: string[] = [];
  const answers: string[] = [];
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
      // Only the exact recipient lookup and empty polls are metadata. Count any extra data.
      if (
        req.op === "voice.chat_target" &&
        req.input?.agent_id === lead.id &&
        Object.keys(req.input).every(
          (key) => key === "agent_id" || (key === "choice" && req.input.choice === null),
        )
      )
        return server.send(raw);
      if (req.op === "voice.incoming_calls" && JSON.stringify(req.input) === "{}") return server.send(raw);
      if (req.op?.startsWith("voice.") || req.op === "messages.send") requests.push(req.op);
      if (req.op?.startsWith("voice.hear")) languages.push(req.input.language);
      if (req.op?.startsWith("voice.hear"))
        return reply({
          text: answers.shift() ?? "One complete turn",
          listen: "this_computer",
          seconds: 1,
          ms: 12,
        });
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
  const mode = hindi ? "वॉइस मोड" : "Voice mode";
  const dialog = page.getByRole("dialog", { name: mode });
  await button(mode).click();
  await expect(button(hindi ? "बात शुरू करें" : "Start talking")).toBeVisible();
  const hold = button("Hold to talk");
  const selectHold = () => dialog.getByRole("radio", { name: "Hold to talk" }).click();
  const input = dialog.getByRole("combobox", { name: "Microphone", exact: true });
  const hearing = () => expect(dialog.getByRole("status")).toHaveText("Hearing you");
  return {
    requests,
    said,
    answers,
    state,
    open,
    button,
    dialog,
    hold,
    selectHold,
    input,
    hearing,
    languages,
  };
}

test("choose and test a microphone privately, remember timing, and handle permission errors", async ({
  app,
  page,
}, info) => {
  const { button, dialog, input, state, open, requests } = await studio(page, app);
  expect((await state()).attempts).toEqual([]);
  await expect(button("Audio settings")).toHaveAttribute("aria-expanded", "false");
  await expect(input).toHaveCount(0);
  await expect(dialog.getByText("On-device transcription")).toBeVisible();
  await expect(dialog).not.toContainText("OpenAI");
  const shortcuts = dialog.getByText("Keyboard shortcuts");
  await shortcuts.press("Enter");
  await expect(dialog.getByText(/Alt \+ M to mute/)).toBeVisible();
  await shortcuts.press("Enter");
  await button("Preview device voice").press("Enter");
  await button("Stop sample").press("Enter");
  await expect(button("Preview device voice")).toBeFocused();
  expect((await state()).attempts).toEqual([]);
  await page.screenshot({ path: info.outputPath("ready.png"), animations: "disabled" });
  await button("Audio settings").press("Enter");
  await expect(button("Back to call")).toHaveAttribute("aria-expanded", "true");
  await expect(dialog.getByText("Off", { exact: true })).toBeVisible();
  const pause = dialog.getByRole("combobox", { name: "Send after silence" });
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
  await button("Audio settings").click();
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
  await expect(dialog).toContainText("Check mute on Desk microphone", { timeout: 12000 });
  await expect.poll(open).toBe(0);
  expect(requests).toEqual([]);
});

test("a silent call names its input and switches microphones without reopening the old one", async ({
  app,
  page,
}) => {
  const { button, dialog, input, state, open, hearing, requests } = await studio(page, app);
  await button("Audio settings").click();
  await input.selectOption("quiet");
  await button("Start talking").click();
  await expect(dialog).toContainText("Check mute on Desk microphone", { timeout: 12000 });
  expect(requests).toEqual([]);
  await button("Change audio").click();
  await expect.poll(open).toBe(0);
  await expect(dialog).not.toContainText("Check mute on Desk microphone");
  await input.selectOption("external");
  await button("Start talking").click();
  await hearing();
  await button("Mute").click();
  await expect.poll(open).toBe(0);
  expect((await state()).attempts).toEqual(["quiet", "external"]);
  expect(requests).toEqual([]);
});

test("sound without words ends a held turn without sending and a new turn still works", async ({
  app,
  page,
}) => {
  const { dialog, hold, selectHold, hearing, open, answers, said, requests } = await studio(page, app);
  answers.push("  ");
  await selectHold();
  await hold.focus();
  await page.keyboard.down("Space");
  await hearing();
  await page.keyboard.up("Space");
  await expect(dialog).toContainText("I heard sound but couldn’t make out any words.");
  await expect(dialog).not.toContainText("No microphone signal.");
  expect(requests).toEqual(["voice.hear_local"]);
  expect(said).toEqual([]);
  await expect.poll(open).toBe(0);
  await hold.focus();
  await page.keyboard.down("Space");
  await hearing();
  await page.keyboard.up("Space");
  await expect.poll(() => said).toEqual(["One complete turn"]);
  await expect(dialog).not.toContainText("I heard sound but couldn’t make out any words.");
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
  await button("Audio settings").click();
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
  await button("Audio settings").click();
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
  await button("Audio settings").click();
  await input.selectOption("external");
  await dialog.getByRole("combobox", { name: "Send after silence" }).selectOption("4000");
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
  await dialog.getByRole("button", { name: "Audio settings" }).click();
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
  await button("Audio settings").click();
  await expect(language).toHaveValue("hi");
  await hold.focus();
  await page.keyboard.press("v");
  expect((await state()).attempts).toHaveLength(2);
});

test("an unsupported language never picks a paid service automatically", async ({ page, app }) => {
  const { dialog, selectHold, hold, state, requests } = await studio(page, app, true);
  await selectHold();
  await dialog.getByRole("button", { name: "Audio settings" }).click();
  const language = dialog.getByRole("combobox", { name: "Dictation language" });
  await language.selectOption("hi");
  await expect(hold).toHaveCount(0);
  await expect(dialog).toContainText("For now, Chausar’s on-device transcription supports English only.");
  const service = dialog.getByRole("checkbox", { name: "Use OpenAI for this call" });
  await expect(service).not.toBeChecked();
  await service.check();
  await expect(hold).toBeVisible();
  await expect(dialog.getByText("OpenAI transcription")).toBeVisible();
  await expect(dialog.getByText(/OpenAI transcribes your voice. Charges apply./)).toBeVisible();
  await service.uncheck();
  await expect(hold).toHaveCount(0);
  await language.selectOption("en");
  await expect(hold).toBeVisible();
  expect((await state()).attempts).toEqual([]);
  expect(requests).toEqual([]);
});

test("Hindi voice controls keep paid audio optional and the microphone off until explicit start", async ({
  page,
  app,
}, info) => {
  await page.setViewportSize({ width: 390, height: 760 });
  await page.emulateMedia({ colorScheme: "dark", reducedMotion: "no-preference" });
  const { button, dialog, state, requests, open } = await studio(page, app, false, true);
  const local = dialog.getByText("इसी डिवाइस पर आवाज़ से टेक्स्ट");
  const fits = async () => {
    expect(
      await dialog.evaluate((box) =>
        [box, ...box.querySelectorAll("header, footer, header span, [class*=overflow-auto]")].every(
          (el) => el.scrollWidth <= el.clientWidth + 1,
        ),
      ),
    ).toBe(true);
  };
  await expect(local).toBeVisible();
  await expect(dialog.getByRole("combobox", { name: "इतनी देर रुकने पर भेजें" })).toHaveValue("900");
  await fits();
  await page.screenshot({ path: info.outputPath("ready-hi.png"), animations: "disabled" });
  await button("ऑडियो सेटिंग").press("Enter");
  await expect(dialog.getByText("बंद", { exact: true })).toBeVisible();
  await expect(local).toBeVisible();
  await button("इस कॉल में इस्तेमाल करें").press("Enter");
  await expect(dialog.getByText("चालू", { exact: true })).toBeVisible();
  await button("कॉल पर लौटें").press("Enter");
  await expect(local).toHaveCount(0);
  await expect(dialog.getByText("OpenAI लाइव ऑडियो")).toBeVisible();
  await expect(dialog.getByText(/US\$0.017/)).toHaveCount(1);
  await expect(dialog.getByText(/US\$0.017/)).toBeInViewport({ ratio: 1 });
  await expect(button("बात शुरू करें")).toBeInViewport({ ratio: 1 });
  await fits();
  await page.screenshot({ path: info.outputPath("live-hi.png"), animations: "disabled" });
  await page.keyboard.press("Escape");
  await expect(button("वॉइस मोड")).toBeFocused();
  await button("वॉइस मोड").press("Enter");
  await expect(local).toBeVisible();
  await expect(dialog).not.toContainText("OpenAI");
  expect((await state()).attempts).toEqual([]);
  expect(requests).toEqual([]);
  await button("बात शुरू करें").press("Enter");
  await expect.poll(open).toBe(1);
  await expect(
    dialog.locator("svg[viewBox='0 0 286 80'] rect").filter({ visible: true }).first(),
  ).toBeVisible();
  await expect
    .poll(() =>
      dialog
        .locator("svg[viewBox='0 0 286 80'] rect[height]")
        .evaluateAll((bars) => bars.some((b) => Number(b.getAttribute("height")) > 10)),
    )
    .toBe(true);
  await page.screenshot({ path: info.outputPath("hearing-hi.png"), animations: "disabled" });
  await page.keyboard.press("Alt+m");
  await expect.poll(open).toBe(0);
  await expect(button("माइक चालू करें")).toBeVisible();
  await fits();
  await page.keyboard.press("Escape");
  await expect(button("वॉइस मोड")).toBeFocused();
});
