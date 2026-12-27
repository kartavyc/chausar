import type { Page } from "@playwright/test";
import { expect, test } from "./fixtures";

test.use({ launchOptions: { args: ["--mute-audio", "--autoplay-policy=no-user-gesture-required"] } });

// Every media stream comes from Web Audio. This test cannot access a physical
// input, screen or privacy pane. Any attempt to transmit sound is intercepted.
async function setup(page: Page, desktop = true) {
  await page.addInitScript((mac) => {
    const save = (key: string, value: string) =>
      sessionStorage.setItem(key, [sessionStorage.getItem(key), value].filter(Boolean).join(","));
    const tracks: MediaStreamTrack[] = [];
    Object.defineProperty(window, "listening", {
      get: () => tracks.some((track) => track.readyState === "live"),
    });
    navigator.mediaDevices.enumerateDevices = async () =>
      ["headset", "denied"].map((deviceId) => ({
        deviceId,
        kind: "audioinput" as const,
        label: deviceId === "headset" ? "Studio headset" : "Desk microphone",
        groupId: "",
        toJSON: () => ({}),
      }));
    navigator.mediaDevices.getUserMedia = async (options) => {
      const id =
        ((options?.audio as MediaTrackConstraints)?.deviceId as { exact?: string })?.exact ?? "default";
      save("inputs", id);
      if (id === "denied" || sessionStorage.getItem("deny")) throw new DOMException("No", "NotAllowedError");
      const ctx = new AudioContext();
      const dest = ctx.createMediaStreamDestination();
      tracks.push(...dest.stream.getAudioTracks());
      Object.defineProperty(tracks.at(-1)!, "label", { value: "Studio headset input 1" });
      const sound = ctx.createOscillator();
      sound.connect(dest);
      sound.start();
      sound.stop(ctx.currentTime + 1);
      return dest.stream;
    };
    if (!mac) return;
    Object.defineProperty(navigator, "platform", { value: "MacIntel" });
    Object.assign(window, {
      __TAURI__: {
        core: {
          invoke: async (name: string, args?: { permission?: string }) => {
            if (name === "screen_access") return sessionStorage.getItem("screen") === "yes";
            if (name === "open_privacy") {
              save("opened", String(args?.permission));
              return;
            }
            if (name === "select_screen") {
              save("attempts", "select");
              if (sessionStorage.getItem("screen") !== "yes") throw new Error("Screen blocked");
              const canvas = document.createElement("canvas");
              canvas.width = 160;
              canvas.height = 80;
              canvas.getContext("2d")!.fillRect(0, 0, 160, 80);
              const blob = await new Promise<Blob>((done) => canvas.toBlob((b) => done(b!)));
              return blob.arrayBuffer();
            }
            throw new Error(name);
          },
        },
      },
    });
  }, desktop);
  const writes: string[] = [];
  await page.routeWebSocket("**/rpc", (socket) => {
    const server = socket.connectToServer();
    socket.onMessage((raw) => {
      const req = JSON.parse(raw.toString());
      if (req.op === "voice.status" || req.op === "voice.local_status") {
        socket.send(
          JSON.stringify({
            id: req.id,
            ok: { ready: true, hindi: true, missing: [], keep: false, kept: 0, listen: "this_computer" },
          }),
        );
        return;
      }
      if (req.op === "voice.live_status") {
        socket.send(JSON.stringify({ id: req.id, ok: { connected: false } }));
        return;
      }
      // The owner can check for a ring without ever opening a microphone.
      if (req.op === "voice.incoming_calls" && JSON.stringify(req.input) === "{}") {
        server.send(raw);
        return;
      }
      if (req.op?.startsWith("voice.") || req.op === "messages.send" || req.op === "computer.open_settings") {
        writes.push(req.op);
        return;
      }
      server.send(raw);
    });
  });
  const history = (key: string) => page.evaluate((key) => sessionStorage.getItem(key), key);
  const listening = () => page.evaluate(() => (window as unknown as { listening: boolean }).listening);
  const button = (name: string) => page.getByRole("button", { name, exact: true });
  return { history, listening, writes, button };
}

test("choose a microphone in Settings, test sound privately and keep that input for Dictate", async ({
  app,
  page,
}, info) => {
  const { history, listening, writes, button } = await setup(page);
  const ws = await app.workspace("Practice room");
  await app.open(page, "/settings/this-device", ws);
  const find = page.getByRole("searchbox", { name: "Search settings" });
  await find.fill("mic");
  await find.press("Enter");
  const target = page.getByRole("group", { name: "Microphone and screen" });
  await expect(target).toBeFocused();
  await expect(target).toContainText("This Mac has not granted screen access.");
  expect(await history("inputs")).toBeNull();
  expect(await history("attempts")).toBeNull();
  expect(await history("opened")).toBeNull();
  await expect(button("Open microphone privacy settings")).toBeVisible();
  const input = target.getByRole("combobox", { name: "Microphone" });
  await input.selectOption("denied");
  await button("Test mic").click();
  await expect(target).toContainText("The microphone is not allowed.");
  expect(await history("opened")).toBeNull();
  await button("Open microphone privacy settings").click();
  expect(await history("opened")).toBe("microphone");
  await input.selectOption("headset");
  await button("Test mic").click();
  await expect(target).toContainText("Testing Studio headset input 1");
  await expect(target).toContainText("Sound detected.");
  expect(await listening()).toBe(true);
  await page.screenshot({ path: info.outputPath("mic.png") });
  await page.evaluate(() => window.dispatchEvent(new Event("blur")));
  await expect.poll(listening).toBe(false);
  await expect(target).toContainText("Microphone test stopped.");
  expect(writes).toEqual([]);
  await page.evaluate(() => sessionStorage.setItem("deny", "yes"));
  await app.open(page, "/chat/new", ws);
  const box = page.locator("textarea[data-message]").last();
  await box.fill("Keep my question");
  await button("Dictate").click();
  await expect(button("Check microphone")).toBeVisible();
  expect(await history("inputs")).toBe("denied,headset,headset");
  await button("Check microphone").click();
  await expect(target).toBeFocused();
  await expect(input).toHaveValue("headset");
  await page.goBack();
  await expect(box).toHaveValue("Keep my question");
  expect(await history("attempts")).toBeNull();
  expect(writes).toEqual([]);
});

test("screen access recovery shows the chosen shortcut, keeps the draft and waits for manual retry", async ({
  app,
  page,
}, info) => {
  const { history, writes, button } = await setup(page);
  const ws = await app.workspace("Private screen");
  await app.open(page, "/settings/shortcuts", ws);
  await button("Change the shortcut for Ask about screen").click();
  await page.keyboard.press("Meta+Shift+j");
  await app.open(page, "/chat/new", ws);
  const box = page.locator("textarea[data-message]").last();
  await box.fill("No screen attached");
  await box.press("Meta+Shift+j");
  const dialog = page.getByRole("dialog", { name: "Ask about screen" });
  await expect(dialog).toContainText("This Mac has not granted screen access.");
  await expect(dialog).toContainText("J");
  expect(await history("opened")).toBeNull();
  await page.screenshot({ path: info.outputPath("screen-help.png") });
  await button("Open screen privacy settings").click();
  expect(await history("opened")).toBe("screen");
  await page.evaluate(() => {
    sessionStorage.setItem("screen", "yes");
    window.dispatchEvent(new Event("focus"));
  });
  await expect(dialog).toContainText("This Mac allows screen access.");
  expect(await history("attempts")).toBe("select");
  await button("Select an area again").click();
  await expect(dialog.locator("canvas")).toBeVisible();
  await expect(dialog).toContainText("While writing a message");
  await expect(dialog).toContainText("J");
  await button("Discard").click();
  await expect(box).toHaveValue("No screen attached");
  expect(await history("attempts")).toBe("select,select");
  expect(await history("inputs")).toBeNull();
  expect(writes).toEqual([]);
});

test("a narrow web client gets site guidance and never opens the host's privacy settings", async ({
  app,
  page,
}, info) => {
  const { history, writes, button } = await setup(page, false);
  await page.setViewportSize({ width: 390, height: 844 });
  const ws = await app.workspace("Mobile practice");
  await app.open(page, "/settings/this-device?show=media-access", ws);
  const target = page.getByRole("group", { name: "Microphone and screen" });
  await target.getByRole("combobox").selectOption("denied");
  await button("Test mic").click();
  await expect(target).toContainText("this site in your browser");
  await expect(button("Open microphone privacy settings")).toHaveCount(0);
  expect(await history("opened")).toBeNull();
  expect(writes).toEqual([]);
  await page.evaluate(() => {
    const prefs = JSON.parse(localStorage.getItem("chausar.prefs") ?? "{}");
    localStorage.setItem("chausar.prefs", JSON.stringify({ ...prefs, language: "hi" }));
  });
  await page.reload();
  const group = page.getByRole("group", { name: "माइक्रोफ़ोन और स्क्रीन" });
  await expect(group).toBeFocused();
  expect(await group.evaluate((el) => el.scrollWidth <= el.clientWidth + 1)).toBe(true);
  await page.screenshot({ path: info.outputPath("device-hi.png") });
  expect(await history("inputs")).toBe("denied");
});

test("an input error in the agent dock stays in the dock, with no automatic recording", async ({
  app,
  page,
}) => {
  const { history, listening, writes, button } = await setup(page, false);
  const ws = await app.workspace("Private drafts");
  await app.call("agents.create", { name: "Arun" }, ws);
  await page.setViewportSize({ width: 390, height: 590 });
  await app.open(page, "/?compact=1", ws);
  await page.getByRole("button", { name: /^Arun/ }).click();
  const box = page.locator("textarea[data-message]").last();
  await box.fill("No audio attached");
  await page.evaluate(() => sessionStorage.setItem("deny", "yes"));
  await button("Dictate").click();
  await button("Check microphone").click();
  const dialog = page.getByRole("dialog", { name: "Check microphone" });
  await dialog.getByRole("combobox").selectOption("headset");
  expect(await history("inputs")).toBe("default");
  await page.evaluate(() => sessionStorage.removeItem("deny"));
  await button("Test mic").click();
  await expect(dialog).toContainText("Sound detected.");
  await page.keyboard.press("Escape");
  await expect(dialog).toBeHidden();
  await expect.poll(listening).toBe(false);
  await expect(page).toHaveURL(/compact=1/);
  await expect(box).toHaveValue("No audio attached");
  expect(await history("inputs")).toBe("default,headset");
  expect(writes).toEqual([]);
});
