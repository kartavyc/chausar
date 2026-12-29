import { expect, test } from "./fixtures";

const words = {
  en: {
    sample: "Sample notice",
    desktop: "Desktop",
    phone: "Phone",
    example: "Friday’s stock list",
    disclaimer: "Nothing goes to a phone.",
    previews: "Show notice previews",
    finished: "Sound when work finishes",
    other: "Sound for other notices",
    testKind: "Notice to test",
    send: "Send a test notice",
    requested: "Test requested on this device.",
    failed: "The test failed.",
    shown: "The browser reports that it showed the test notice.",
    hidden: "Open Chausar to see the update.",
  },
  hi: {
    sample: "नमूना सूचना",
    desktop: "डेस्कटॉप",
    phone: "फ़ोन",
    example: "शुक्रवार के स्टॉक की सूची",
    disclaimer: "फ़ोन पर कुछ नहीं भेजा जाता।",
    previews: "सूचना की झलक दिखाएँ",
    finished: "काम पूरा होने पर आवाज़ बजाएँ",
    other: "दूसरी सूचनाओं पर आवाज़ बजाएँ",
    testKind: "जाँच के लिए सूचना",
    send: "परीक्षण सूचना भेजें",
    requested: "इस डिवाइस पर नमूना दिखाने का अनुरोध किया है।",
    failed: "नमूना नहीं भेज सके।",
    shown: "ब्राउज़र के अनुसार नमूना सूचना दिखाई गई।",
    hidden: "अपडेट देखने के लिए Chausar खोलें।",
  },
};

for (const language of ["en", "hi"] as const) {
  test(`a narrow keyboard preview stays local and both test sounds respect privacy in ${language}`, async ({
    page,
    app,
  }) => {
    const workspace = await app.workspace("Fictional paper store");
    await page.setViewportSize({ width: 360, height: 800 });
    await page.addInitScript((language) => {
      const saved = JSON.parse(localStorage.getItem("chausar.prefs") ?? "{}");
      localStorage.setItem("chausar.prefs", JSON.stringify({ ...saved, language, desktopNotices: true }));
      class LocalNotice {
        static permission = "granted";
        static requestPermission() {
          sessionStorage.setItem("permission-request", "unexpected");
          throw Error("Tests may not prompt");
        }
        onshow?: () => void;
        onerror?: () => void;
        constructor(title: string, options: NotificationOptions) {
          calls.push({ title, body: options.body, silent: options.silent });
          notes.push(this);
        }
        close() {}
      }
      const notes: LocalNotice[] = [];
      const calls: unknown[] = [];
      Object.assign(window, {
        Notification: LocalNotice,
        calls,
        showTest: () => notes.at(-1)?.onshow?.(),
        failTest: () => notes.at(-1)?.onerror?.(),
      });
    }, language);
    const w = words[language];
    await app.open(page, "/settings/this-device?show=notices", workspace);
    const section = page.locator("#setting-notices");
    const sample = section.getByRole("group", { name: w.sample });
    const finished = section.getByRole("switch", { name: w.finished });
    const other = section.getByRole("switch", { name: w.other });
    const previews = section.getByRole("switch", { name: w.previews });
    const send = section.getByRole("button", { name: w.send });
    const calls = () => page.evaluate(() => Reflect.get(window, "calls"));
    await expect(sample).toContainText(w.hidden);
    await section.getByRole("radio", { name: w.desktop }).press("ArrowRight");
    await expect(section.getByRole("radio", { name: w.phone })).toBeChecked();
    await expect(section).toContainText(w.disclaimer);
    await previews.press("Space");
    await expect(sample).toContainText(w.example);
    await expect(sample).not.toContainText("Fictional paper store");
    await previews.press("Space");
    await expect(sample).not.toContainText(w.example);
    await expect(finished).not.toBeChecked();
    await finished.press("Space");
    await expect(other).not.toBeChecked();
    expect(
      await section.evaluate((el) => {
        const bounds = el.getBoundingClientRect();
        return [...el.querySelectorAll("button, p, label")].every((control) => {
          const rect = control.getBoundingClientRect();
          return (
            rect.left >= bounds.left - 1 &&
            rect.right <= bounds.right + 1 &&
            (control.getAttribute("role") === "switch" || control.scrollWidth <= control.clientWidth + 1)
          );
        });
      }),
    ).toBe(true);
    expect(await calls()).toEqual([]);
    await page.reload();
    await expect(finished).toBeChecked();
    await expect(other).not.toBeChecked();
    expect(await calls()).toEqual([]);
    await send.press("Enter");
    await expect(section).toContainText(w.requested);
    await page.evaluate(() => Reflect.get(window, "showTest")());
    await expect(section).toContainText(w.shown);
    await section
      .getByRole("radiogroup", { name: w.testKind })
      .getByRole("radio", { checked: true })
      .press("ArrowRight");
    await expect(section).not.toContainText(w.shown);
    await send.press("Enter");
    await page.evaluate(() => Reflect.get(window, "failTest")());
    await expect(section.getByRole("alert")).toContainText(w.failed);
    expect(await calls()).toEqual([
      { title: "Chausar", body: w.hidden, silent: false },
      { title: "Chausar", body: w.hidden, silent: true },
    ]);
    expect(await page.evaluate(() => sessionStorage.getItem("permission-request"))).toBeNull();
  });
}

test("a denied desktop permission and a rejected test never claim delivery or ask for access", async ({
  page,
  app,
}) => {
  const workspace = await app.workspace("Sample paper store");
  await page.addInitScript(() => {
    Reflect.deleteProperty(window, "Notification");
    const config = {
      enabled: true,
      previews: false,
      muted_until: 0,
      sound: false,
      finished_sound: false,
      permission: "blocked",
    };
    const actions: unknown[] = [];
    Object.assign(window, {
      actions,
      allowFixture: () => {
        config.permission = "silent";
        window.dispatchEvent(new Event("focus"));
      },
      __TAURI__: {
        core: {
          invoke: async (
            command: string,
            input: { test?: boolean; authorize?: boolean; change?: { kind: string; on: boolean } } = {},
          ) => {
            if (command !== "notice_preferences") throw Error("Unsupported");
            if (input.change || input.test || input.authorize) actions.push(input);
            if (input.change?.kind === "finished_sound") config.finished_sound = input.change.on;
            if (input.test) throw "delivery";
            return { ...config };
          },
        },
      },
    });
  });
  await app.open(page, "/settings/this-device?show=notices", workspace);
  const section = page.locator("#setting-notices");
  const send = section.getByRole("button", { name: "Send a test notice" });
  await expect(section).toContainText("Notices are blocked.");
  await expect(send).toHaveCount(0);
  await page.evaluate(() => Reflect.get(window, "allowFixture")());
  await expect(send).toBeVisible();
  await section.getByRole("switch", { name: "Sound when work finishes" }).press("Space");
  await expect(section).toContainText("System sounds are off for Chausar.");
  await send.press("Enter");
  await expect(section.getByRole("alert")).toContainText("The test failed.");
  await expect(section).not.toContainText("Test requested");
  expect(await page.evaluate(() => Reflect.get(window, "actions"))).toEqual([
    { change: { kind: "finished_sound", on: true } },
    { test: true, finished: true, hindi: false },
  ]);
});
