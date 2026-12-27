import { expect, test } from "./fixtures";
import type { Page } from "@playwright/test";

test.use({ launchOptions: { args: ["--mute-audio"] } });

type Playback = {
  calls: { words: string; voice: string; speed: number }[];
  mic: number;
  cancelled: number;
  finish: (i: number) => void;
};
function playback() {
  return (window as unknown as { helper: Playback }).helper;
}
async function voices(page: Page, installed = true) {
  await page.addInitScript((hasLocal) => {
    const said: SpeechSynthesisUtterance[] = [];
    const helper: Playback = {
      mic: 0,
      cancelled: 0,
      calls: [],
      finish: (i) => said[i]?.onend?.({} as SpeechSynthesisEvent),
    };
    Object.assign(window, { helper });
    navigator.mediaDevices.getUserMedia = async () => {
      helper.mic++;
      throw Error("Microphone forbidden");
    };
    Object.defineProperty(window, "SpeechSynthesisUtterance", {
      value: class {
        constructor(public text: string) {}
      },
    });
    Object.defineProperty(window, "speechSynthesis", {
      value: {
        getVoices: () => [
          { name: "Network", lang: "en-IN", localService: false },
          ...(hasLocal ? [{ name: "Local", lang: "en-IN", localService: true }] : []),
        ],
        speak: (u: SpeechSynthesisUtterance) => {
          said.push(u);
          helper.calls.push({ words: u.text, voice: u.voice?.name ?? "unspecified", speed: u.rate });
          u.onstart?.({} as SpeechSynthesisEvent);
        },
        // Real engines sometimes skip onend on cancel or issue it out of order.
        cancel: () => {
          helper.cancelled++;
        },
        addEventListener: () => {},
        removeEventListener: () => {},
      },
    });
  }, installed);
  const read = async () => {
    const row = page.getByRole("article").filter({ hasText: "First line" }).first();
    await row.hover();
    await row.getByRole("button", { name: "More for this message" }).click();
    await page.getByRole("menuitem", { name: "Read aloud", exact: true }).click();
  };
  const inspect = () => page.evaluate(playback);
  const finish = (i: number) =>
    page.evaluate((n) => (window as unknown as { helper: Playback }).helper.finish(n), i);
  return { read, inspect, finish };
}

test("local reading can navigate, pause, resume, change speed and stop without stale speech", async ({
  app,
  page,
}, info) => {
  const { read, inspect, finish } = await voices(page);
  const ws = await app.workspace("Studio");
  const { id } = (await app.call("conversations.create", { title: "Read" }, ws)) as { id: string };
  await app.call("messages.send", { conversation_id: id, text: "First line. Second line. Third line." }, ws);
  await app.open(page, "/chat/" + id, ws);
  await read();
  const bar = page.getByRole("group", { name: "Message playback" });
  const press = (name: string) => bar.getByRole("button", { name, exact: true }).click();
  await expect(bar).toContainText("1 of 3");
  expect((await inspect()).calls).toEqual([{ words: "First line.", voice: "Local", speed: 1 }]);
  await press("Pause reading");
  await finish(0);
  await press("Next sentence");
  expect((await inspect()).calls).toHaveLength(1);
  await expect(bar).toContainText("2 of 3");
  await press("Resume sentence");
  await expect.poll(async () => (await inspect()).calls.at(-1)?.words).toBe("Second line.");
  await bar.getByLabel("Reading speed").selectOption("1.5");
  await finish(1);
  await expect(bar).toContainText("2 of 3");
  expect((await inspect()).calls.at(-1)?.speed).toBe(1.5);
  await finish(2);
  await expect(bar).toContainText("3 of 3");
  await press("Previous sentence");
  await expect(bar).toContainText("2 of 3");
  await page.screenshot({ path: info.outputPath("player.png") });
  await press("Stop reading");
  await finish(4);
  await expect(bar).toHaveCount(0);
  expect((await inspect()).calls).toHaveLength(5);
  await read();
  expect((await inspect()).calls.at(-1)?.speed).toBe(1.5);
  const before = (await inspect()).cancelled;
  await page.getByRole("link", { name: "Home", exact: true }).click();
  await expect.poll(async () => (await inspect()).cancelled).toBeGreaterThan(before);
  await finish(5);
  expect(await inspect()).toMatchObject({ mic: 0 });
  expect((await inspect()).calls).toHaveLength(6);
});

test("selection is confined to a message and cannot continue into microphone use or a hidden page", async ({
  app,
  page,
}, info) => {
  const { read, inspect, finish } = await voices(page);
  const ws = await app.workspace("Harbour");
  const { id } = (await app.call("conversations.create", { title: "Selection" }, ws)) as { id: string };
  await app.call("messages.send", { conversation_id: id, text: "First line. Only this. Other words." }, ws);
  await app.open(page, "/chat/" + id, ws);
  const prose = page.locator(".chat-prose").filter({ hasText: "Only this" }).first();
  await expect(page.getByText("Here is a short answer.").first()).toBeVisible();
  await prose.click();
  const selected = await prose.evaluate((el) => {
    const range = document.createRange();
    const node = el.querySelector("p")!.firstChild!;
    range.setStart(node, 12);
    range.setEnd(node, 22);
    window.getSelection()!.removeAllRanges();
    window.getSelection()!.addRange(range);
    return window.getSelection()!.toString();
  });
  expect(selected).toBe("Only this.");
  await expect(page.getByRole("button", { name: "Read selection" })).toBeVisible();
  await page.getByRole("button", { name: "Read selection" }).click();
  expect((await inspect()).calls).toEqual([{ words: "Only this.", voice: "Local", speed: 1 }]);
  await page.setViewportSize({ width: 390, height: 844 });
  const bar = page.getByRole("group", { name: "Message playback" });
  await expect(bar).toBeVisible();
  await page.screenshot({ path: info.outputPath("selection.png") });
  expect(await bar.evaluate((el) => el.scrollWidth <= el.clientWidth)).toBe(true);
  await page.getByRole("button", { name: "Voice mode" }).click();
  await expect(bar).toHaveCount(0);
  await page.keyboard.press("Escape");
  await page.setViewportSize({ width: 1200, height: 800 });
  await read();
  await expect(bar).toBeVisible();
  await page.evaluate(() => {
    Object.defineProperty(document, "hidden", { value: true, configurable: true });
    document.dispatchEvent(new Event("visibilitychange"));
  });
  await finish(1);
  expect((await inspect()).calls).toHaveLength(2);
  expect((await inspect()).mic).toBe(0);
});

test("no installed reader never falls back to a network or default voice", async ({ app, page }) => {
  const { read, inspect } = await voices(page, false);
  const ws = await app.workspace("Studio");
  const { id } = (await app.call("conversations.create", { title: "Private" }, ws)) as { id: string };
  await app.call("messages.send", { conversation_id: id, text: "First line. Confidential." }, ws);
  await app.open(page, "/chat/" + id, ws);
  await read();
  await expect(page.getByText(/No installed voice for this language/)).toBeVisible();
  expect(await inspect()).toMatchObject({ calls: [], mic: 0 });
});
