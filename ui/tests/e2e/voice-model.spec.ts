// Keep the picker in a stand-in shell. With a packaged engine and a local
// fixture, the actual pinned model is verified and installed in the test home.
import { existsSync } from "node:fs";
import { dirname, join } from "node:path";
import type { Page } from "@playwright/test";
import { engineBinary } from "./engine";
import { expect, test, KEYS, type Stage } from "./fixtures";

type Call = { server: string; workspace: string; ticket?: number; install?: boolean; hindi?: boolean };
const installed = process.env.VOICE_LOCAL_MODEL && existsSync(join(dirname(engineBinary()), "whisper-cli"));
const button = (page: Page, name: string) => page.getByRole("button", { name, exact: true });

async function setup(
  page: Page,
  app: Stage,
  workspace: string,
  shell: boolean | Pick<Stage, "url" | "token">,
  hindiTheme?: "light" | "dark",
) {
  await app.call("providers.connect", { id: "openai", key: KEYS.good });
  const picked: Call[] = [];
  const finished: Call[] = [];
  const status: string[] = [];
  const forbidden: string[] = [];
  let chosen: () => Promise<number | null> = async () => null;
  let ready = false;
  await page.exposeFunction("nativeVoice", async (name: string, args: Call) => {
    if (name === "choose_voice_model") {
      picked.push(args);
      return await chosen();
    }
    finished.push(args);
    if (args.ticket === 12) return "invalid";
    if (args.install) {
      if (installed) {
        await app.call(
          "content.tool_add_file",
          { name: "model:whisper-base", path: process.env.VOICE_LOCAL_MODEL },
          workspace,
        );
      }
      ready = true;
    }
    return null;
  });
  const local = typeof shell === "boolean" ? app : shell;
  await page.addInitScript(
    ({ url, token, shell, theme }) => {
      if (theme) localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi", theme }));
      navigator.mediaDevices.getUserMedia = async () => {
        sessionStorage.setItem("microphone", "opened");
        throw new DOMException("blocked", "NotAllowedError");
      };
      Object.assign(window, {
        __CHAUSAR__: shell ? { url, token, platform: "desktop" } : undefined,
        __TAURI__: {
          webview: { getCurrentWebview: () => ({ label: "main" }) },
          event: { listen: async () => () => {} },
          core: {
            invoke: async (name: string, args: Call) => {
              if (!["choose_voice_model", "finish_voice_model"].includes(name)) throw Error("unsupported");
              const result = await (
                window as unknown as { nativeVoice: (name: string, args: Call) => Promise<unknown> }
              ).nativeVoice(name, args);
              if (result === "invalid") throw "invalid";
              return result;
            },
          },
        },
      });
    },
    { url: local.url, token: local.token, shell: !!shell, theme: hindiTheme },
  );
  await page.routeWebSocket("**/rpc", (socket) => {
    const server = socket.connectToServer();
    socket.onMessage((raw) => {
      const req = JSON.parse(raw.toString());
      if (["voice.status", "voice.local_status"].includes(req.op)) {
        status.push(req.op);
        if (ready && !installed) {
          socket.send(
            JSON.stringify({
              id: req.id,
              ok: { ready: true, listen: "this_computer", keep: false, hindi: false, kept: 0, missing: [] },
            }),
          );
          return;
        }
      }
      if (
        [
          "content.tool_add_file",
          "content.tool_install",
          "voice.hear",
          "voice.hear_local",
          "voice.live",
          "voice.setup",
        ].includes(req.op)
      ) {
        forbidden.push(req.op);
        socket.send(JSON.stringify({ id: req.id, error: { code: "denied", message: "blocked" } }));
        return;
      }
      server.send(raw);
    });
  });
  await app.open(page, "/", workspace);
  const hindi = !!hindiTheme;
  const label = hindi ? "वॉइस मोड" : "Voice mode";
  if (shell) await button(page, hindi ? "और विकल्प" : "More actions").press("Enter");
  const start = shell ? page.getByRole("menuitem", { name: label }) : button(page, label);
  await expect(start).toBeEnabled();
  await start.focus();
  await expect(start).toBeFocused();
  await page.keyboard.press("Enter");
  const dialog = page.getByRole("dialog", { name: hindi ? "वॉइस मोड" : "Voice mode" });
  const picker = button(page, hindi ? "मौजूदा मॉडल चुनें" : "Choose existing model");
  if (!hindi) await expect(dialog.getByRole("button", { name: /148 MB/ })).toBeVisible();
  return {
    dialog,
    picker,
    picked,
    finished,
    status,
    forbidden,
    select: (next: () => Promise<number | null>) => {
      chosen = next;
    },
  };
}

test("the installed owner can cancel, recover from a wrong file and add an offline model without starting a call", async ({
  fresh: app,
  page,
}, info) => {
  const ws = await app.workspace("Studio");
  const { dialog, picker, picked, finished, status, forbidden, select } = await setup(page, app, ws, true);
  await expect(picker).toBeVisible();
  await expect(dialog).toContainText("ggml-base.bin");
  await expect(dialog).toContainText("Chausar verifies the file before installing it.");
  await expect(dialog).not.toContainText("checksum");
  if (installed) await expect(dialog).not.toContainText("is not installed");
  await page.screenshot({ path: info.outputPath("model-setup.png"), animations: "disabled" });
  await picker.press("Enter");
  await expect.poll(() => picked.length).toBe(1);
  await expect(picker).toBeEnabled();
  expect(finished).toEqual([]);
  select(async () => 12);
  await picker.press("Enter");
  await expect(dialog.getByRole("alert")).toContainText("Choose the original ggml-base.bin");
  await expect(button(page, "Start talking")).toHaveCount(0);
  select(async () => 13);
  status.length = 0;
  await picker.press("Enter");
  await expect(button(page, "Start talking")).toBeVisible();
  await expect(dialog.getByText("On-device transcription")).toBeVisible();
  await expect(picker).toHaveCount(0);
  expect(status).toEqual(expect.arrayContaining(["voice.status", "voice.local_status"]));
  expect(picked).toEqual(Array(3).fill({ server: app.url, workspace: ws, hindi: false }));
  expect(finished).toEqual(
    [12, 13].map((ticket) => ({ server: app.url, workspace: ws, ticket, install: true })),
  );
  expect(forbidden).toEqual([]);
  expect(await page.evaluate(() => sessionStorage.getItem("microphone"))).toBeNull();
  if (installed) {
    expect(await app.call("voice.local_status", {}, ws)).toMatchObject({
      ready: true,
      listen: "this_computer",
    });
    expect(await app.call("voice.status", {}, ws)).toMatchObject({ ready: true, listen: "this_computer" });
  }
});

test("changing workspace discards a delayed native selection", async ({ fresh: app, page }) => {
  const ws = await app.workspace("First workspace");
  await app.workspace("Second workspace");
  const { dialog, picker, picked, finished, select, forbidden } = await setup(page, app, ws, true);
  const wait = Promise.withResolvers<number>();
  select(() => wait.promise);
  await picker.click();
  await expect.poll(() => picked.length).toBe(1);
  await dialog.getByRole("button", { name: /Who can read this chat/ }).click();
  await page
    .getByRole("region", { name: "Switch workspace" })
    .getByRole("button", { name: /Second workspace/ })
    .click();
  await expect(
    page.getByRole("button", { name: /Second workspace.*Who can read this chat/ }).first(),
  ).toBeVisible();
  wait.resolve(19);
  await expect.poll(() => finished).toEqual([{ server: app.url, workspace: ws, ticket: 19, install: false }]);
  expect(forbidden).toEqual([]);
  expect(await app.call("voice.local_status", {}, ws)).toMatchObject({ ready: false });
  expect(await page.evaluate(() => sessionStorage.getItem("microphone"))).toBeNull();
});

test("a web session never offers a native file or path even when a bridge exists", async ({
  fresh: app,
  page,
}) => {
  const ws = await app.workspace("Web");
  const { dialog, picker, picked, forbidden } = await setup(page, app, ws, false);
  await expect(picker).toHaveCount(0);
  await expect(dialog).not.toContainText("ggml-base.bin");
  await expect(dialog.locator("input[type=file]")).toHaveCount(0);
  expect(picked).toEqual([]);
  expect(forbidden).toEqual([]);
});

test("Hindi setup can choose English on the device without enabling paid speech", async ({
  fresh: app,
  page,
}, info) => {
  const ws = await app.workspace("Studio");
  await page.setViewportSize({ width: 390, height: 760 });
  const { dialog, picker, picked, select, forbidden } = await setup(page, app, ws, true, "dark");
  await expect(dialog).toContainText("अभी डिवाइस पर Chausar सिर्फ़ अंग्रेज़ी समझता है।");
  await expect(picker).toHaveCount(0);
  await expect(dialog.getByRole("button", { name: /148 MB/ })).toHaveCount(0);
  await expect(dialog.getByRole("radio", { name: "OpenAI" })).toHaveAttribute("aria-checked", "false");
  expect(forbidden).toEqual([]);
  await page.screenshot({ path: info.outputPath("language-hi.png"), animations: "disabled" });
  await button(page, "बोलने की भाषा अंग्रेज़ी करें").press("Enter");
  const input = dialog.getByRole("combobox", { name: "बोलने की भाषा" });
  await expect(input).toHaveValue("en");
  await input.selectOption("hi");
  await expect(picker).toHaveCount(0);
  await expect(button(page, "बात शुरू करें")).toHaveCount(0);
  await input.selectOption("en");
  await expect(picker).toBeInViewport({ ratio: 1 });
  await expect(dialog.getByRole("button", { name: /148 MB/ })).toBeVisible();
  await page.screenshot({ path: info.outputPath("model-hi.png"), animations: "disabled" });
  select(async () => 14);
  await picker.press("Enter");
  await expect(button(page, "बात शुरू करें")).toBeVisible();
  await expect(dialog.getByText("इसी डिवाइस पर आवाज़ से टेक्स्ट")).toBeVisible();
  await expect(page.locator("html")).toHaveAttribute("lang", /^hi/);
  expect(picked).toEqual([{ server: app.url, workspace: ws, hindi: true }]);
  expect(await page.evaluate(() => sessionStorage.getItem("microphone"))).toBeNull();
  expect(forbidden).toEqual([]);
});

test("a desktop connected to another engine never offers its host model picker", async ({
  app: host,
  fresh: remote,
  page,
}) => {
  const ws = await remote.workspace("Remote office");
  const { dialog, picker, picked, forbidden } = await setup(page, remote, ws, host);
  await expect(dialog.locator("header")).toContainText("Remote office");
  await expect(dialog).toContainText("For now, Chausar’s on-device transcription supports English only.");
  await expect(picker).toHaveCount(0);
  await expect(dialog).not.toContainText("ggml-base.bin");
  expect(picked).toEqual([]);
  expect(forbidden).toEqual([]);
});

for (const [width, theme] of [
  [360, "light"],
  [390, "dark"],
] as const) {
  test.describe(`Hindi phone at ${width}px`, () => {
    test.use({ hasTouch: true, viewport: { width, height: 740 } });

    test("voice setup, language fallback and typing keep the composer draft private", async ({
      fresh: app,
      page,
    }, info) => {
      await page.addInitScript(() => {
        navigator.mediaDevices.enumerateDevices = async () => [];
        Object.defineProperty(speechSynthesis, "getVoices", {
          value: () => [{ lang: "hi-IN", name: "Test", voiceURI: "test", localService: true }],
        });
      });
      const ws = await app.workspace("Studio");
      const { dialog, picker, select, forbidden } = await setup(page, app, ws, true, theme);
      const note = dialog.getByText("ड्राफ़्ट और फ़ाइलें लिखने वाली जगह पर ही रहेंगी।");
      const explanation = dialog.getByText(/अभी डिवाइस पर Chausar सिर्फ़ अंग्रेज़ी समझता है।/);
      const language = dialog.getByRole("combobox", { name: "बोलने की भाषा" });
      const draft = "Private composer words";
      const checkDraft = async () => {
        await expect(note).toBeInViewport({ ratio: 1 });
        await expect(dialog).not.toContainText(draft);
        expect(
          await dialog.evaluate((box) =>
            [box, ...box.querySelectorAll("header, footer, [class*=overflow-auto]")].every(
              (el) => el.scrollWidth <= el.clientWidth + 1,
            ),
          ),
        ).toBe(true);
      };
      await expect(explanation).toBeVisible();
      await expect(note).toHaveCount(0);
      await page.keyboard.press("Escape");
      const composer = page.getByRole("textbox").first();
      await composer.fill(draft);
      const mode = button(page, "वॉइस मोड");
      await expect(mode).toBeInViewport({ ratio: 1 });
      const accent = await mode.evaluate((el) => {
        const sample = document.createElement("span");
        sample.style.cssText = "color:var(--accent-text);background:var(--accent-soft)";
        el.append(sample);
        const { color, backgroundColor } = getComputedStyle(sample);
        sample.remove();
        return { color, backgroundColor };
      });
      await expect(mode).toHaveCSS("color", accent.color);
      await expect(mode).toHaveCSS("background-color", accent.backgroundColor);
      await expect(button(page, "बोलकर लिखें")).not.toHaveCSS("color", accent.color);
      await page.screenshot({ path: info.outputPath("composer-hi.png") });
      await mode.click();
      await checkDraft();
      await button(page, "ऑडियो सेटिंग").click();
      await checkDraft();
      await expect(explanation).toBeInViewport({ ratio: 1 });
      await expect(language).toHaveValue("app");
      await expect(picker).toHaveCount(0);
      await expect(dialog.getByRole("button", { name: /148 MB/ })).toHaveCount(0);
      await page.screenshot({ path: info.outputPath("settings-hi.png") });
      await button(page, "बोलने की भाषा अंग्रेज़ी करें").click();
      await expect(language).toHaveValue("en");
      await expect(picker).toBeInViewport({ ratio: 1 });
      await expect(dialog.getByRole("button", { name: /148 MB/ })).toBeInViewport({ ratio: 1 });
      await checkDraft();
      await page.screenshot({ path: info.outputPath("english-model-hi.png") });
      select(async () => 27);
      await picker.click();
      await expect(button(page, "बात शुरू करें")).toBeVisible();
      await language.selectOption("hi");
      await expect(explanation).toBeVisible();
      await checkDraft();
      await button(page, "कॉल पर लौटें").click();
      await expect(explanation).toBeInViewport({ ratio: 1 });
      await checkDraft();
      await button(page, "लिखें और सुनें").click();
      const typed = dialog.getByRole("textbox", { name: "अपना संदेश लिखें" });
      await expect(typed).toBeFocused();
      await expect(typed).toHaveValue("");
      await checkDraft();
      await page.screenshot({ path: info.outputPath("typing-hi.png") });
      await page.keyboard.press("Escape");
      await expect(composer).toHaveValue(draft);
      expect(forbidden).toEqual([]);
      expect(await page.evaluate(() => sessionStorage.getItem("microphone"))).toBeNull();
    });
  });
}
