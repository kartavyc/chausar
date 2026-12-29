import type { Page } from "@playwright/test";
import { button, chat, editor, openChat } from "./agent-windows";
import { computers } from "./computers";
import { expect, test } from "./fixtures";

const desktop = "http://tauri.localhost";
type Computer = { key: string; access: string };

// Stand in only for the shell's local windows. The renderer resolves the
// opaque launch against real saved logins and checks the two live engines.
async function shell(page: Page, beforeLoad?: () => Promise<void>) {
  const bound = new Map<Page, Computer>();
  const launches = new Map<Page, string>();
  const focused: Page[] = [];
  const opened: Page[] = [];
  const requests: object[] = [];
  let supported = true;
  async function attach(view: Page, label: string) {
    view.on("close", () => bound.delete(view));
    await view.addInitScript((label) => {
      if (location.origin !== "http://tauri.localhost") return;
      Object.defineProperty(navigator, "platform", { value: "Linux x86_64" });
      const native = (
        window as unknown as { fixtureWindow: (name: string, args: object) => Promise<unknown> }
      ).fixtureWindow;
      Object.assign(window, {
        __CHAUSAR_COMPUTER_WINDOWS__: true,
        __TAURI__: {
          webview: { getCurrentWebview: () => ({ label }) },
          window: {
            getCurrentWindow: () => ({
              label,
              onCloseRequested: async (handle: (event: Event) => void) => {
                window.addEventListener("fixture.close-request", handle);
                return () => window.removeEventListener("fixture.close-request", handle);
              },
            }),
          },
          core: {
            invoke: async (name: string, args: { action: string; key?: string }) => {
              if (name === "agent_dock" && args.action === "open" && args.key)
                sessionStorage.setItem("fixture.open", args.key);
              if (name === "computer_window" && args.action === "close") {
                sessionStorage.setItem("fixture.closed", label);
                return "closed";
              }
              if (name === "show_computer" || name === "computer_window") return native(name, args);
            },
          },
        },
      });
    }, label);
  }
  await page
    .context()
    .exposeBinding(
      "fixtureWindow",
      async ({ page: source }, name: string, args: { action?: string; computer: Computer }) => {
        requests.push(args);
        if (name === "computer_window") {
          if (args.action === "take") {
            const key = launches.get(source);
            launches.delete(source);
            return key;
          }
          if (args.action === "bind") bound.set(source, args.computer);
          if (args.action === "clear") bound.delete(source);
          return;
        }
        if (!supported) return false;
        const match = [...bound].find(([view, c]) => view !== source && c.key === args.computer.key);
        if (match) {
          if (match[1].access !== args.computer.access) return false;
          await match[0].bringToFront();
          focused.push(match[0]);
          return true;
        }
        const other = await page.context().newPage();
        bound.set(other, args.computer);
        launches.set(other, args.computer.key);
        await attach(other, "main-" + (opened.length + 1));
        await beforeLoad?.();
        await other.goto(desktop + "/?recover=1");
        opened.push(other);
        return true;
      },
    );
  await attach(page, "main");
  return {
    bound,
    opened,
    focused,
    requests,
    attach,
    fail: () => {
      supported = false;
    },
  };
}

test("computer switches reuse the matching desk, leave both drafts alone and replace a closed window", async ({
  app,
  fresh,
  page,
}) => {
  const { host, here, there, remoteAgent, link } = await computers(page, app, fresh, "member");
  const id = await chat(fresh, there, remoteAgent.id, "Private remote estimate");
  const windows = await shell(page);
  await page.goto(desktop + "/chat/new");
  await editor(page).fill("Keep this here");
  const rail = page.getByRole("navigation", { name: "Computers", exact: true });
  const remote = rail.getByRole("button").nth(1);
  await remote.evaluate((el: HTMLButtonElement) => {
    el.click();
    el.click();
  });
  await expect.poll(() => windows.opened.length).toBe(1);
  const other = windows.opened[0]!;
  await expect(other.getByRole("button", { name: /All computers/ })).toContainText(host);
  await other.getByRole("button", { name: /All computers/ }).click();
  await button(other, "Open latest chat with Studio").click();
  await editor(other).fill("Quote from the other desk");
  await expect(page.locator("body")).not.toContainText(/Private remote estimate|Quote from the other desk/);
  await expect(other.locator("body")).not.toContainText(/Keep this here|Private assistant|Other work/);
  await other.getByRole("navigation", { name: "Computers", exact: true }).getByRole("button").first().click();
  await expect.poll(() => windows.focused.at(-1) === page).toBe(true);
  await expect(editor(page)).toHaveValue("Keep this here");
  await editor(page).press("Control+Shift+Digit2");
  await expect.poll(() => windows.focused.at(-1) === other).toBe(true);
  await expect(editor(other)).toHaveValue("Quote from the other desk");
  await page.bringToFront();
  await page.getByRole("button", { name: /^Workspace: / }).click();
  await page.getByRole("menuitem", { name: "Server", exact: true }).press("ArrowRight");
  await page.getByRole("menuitemcheckbox", { name: host, exact: true }).click();
  await expect.poll(() => windows.focused.length).toBe(3);
  expect(windows.focused.at(-1)).toBe(other);
  expect(windows.opened).toHaveLength(1);
  const key = await openChat(other);
  const dedicated = await page.context().newPage();
  await windows.attach(dedicated, "compact-" + key);
  await dedicated.goto(desktop + "/?compact=1");
  await button(dedicated, "Continue writing here").click();
  await expect(editor(dedicated)).toHaveValue("Quote from the other desk");
  expect(windows.bound.has(dedicated)).toBe(false);
  await dedicated.close();
  await expect(editor(other)).toHaveValue("Quote from the other desk");
  // The OS close button must also preserve a newer edit when the second
  // desk owns the draft. The primary window keeps its normal hide action.
  const requestClose = (view: Page) =>
    view.evaluate(() => !dispatchEvent(new Event("fixture.close-request", { cancelable: true })));
  expect(await requestClose(page)).toBe(false);
  await other.evaluate(() => {
    const write = Storage.prototype.setItem;
    Storage.prototype.setItem = function (key, value) {
      if (key.startsWith("chausar.chat-draft.v1.") && sessionStorage.getItem("fixture.full"))
        throw new DOMException("Full", "QuotaExceededError");
      write.call(this, key, value);
    };
    sessionStorage.setItem("fixture.full", "1");
  });
  await editor(other).fill("Keep this last correction");
  expect(await requestClose(other)).toBe(true);
  await expect(other.getByText(/resolve unsaved drafts/)).toBeVisible();
  expect(await other.evaluate(() => sessionStorage.getItem("fixture.closed"))).toBeNull();
  await expect(editor(other)).toHaveValue("Keep this last correction");
  await other.evaluate(() => sessionStorage.removeItem("fixture.full"));
  await editor(other).fill("Saved correction");
  expect(await requestClose(other)).toBe(true);
  await expect.poll(() => other.evaluate(() => sessionStorage.getItem("fixture.closed"))).toBe("main-1");
  await other.close();
  await remote.click();
  await expect.poll(() => windows.opened.length).toBe(2);
  await expect(windows.opened[1]!.getByRole("button", { name: /All computers/ })).toContainText(host);
  await expect(editor(page)).toHaveValue("Keep this here");
  expect(await page.evaluate(() => JSON.parse(localStorage.getItem("chausar.servers")!).current)).toBe(
    new URL(app.url).host,
  );
  expect(await app.call("conversations.list", {}, here)).toEqual([]);
  expect(await fresh.call("conversations.list", {}, there)).toHaveLength(1);
  expect(await fresh.call("messages.list", { conversation_id: id }, there)).toEqual([]);
  for (const value of [link.token, app.token, host, here, there, id, "Studio", "Quote", "Keep this here"])
    expect(JSON.stringify(windows.requests).includes(value)).toBe(false);
});

test("at 390px the Hindi picker leaves a draft in place on refusal, and offers an explicit fallback", async ({
  app,
  fresh,
  page,
}) => {
  const { host, here, there } = await computers(page, app, fresh, "member");
  const windows = await shell(page);
  await page.addInitScript(() => localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi" })));
  await page.setViewportSize({ width: 390, height: 844 });
  await page.goto(desktop + "/chat/new");
  await editor(page).fill("स्थानीय ड्राफ़्ट");
  const choose = async () => {
    await page.getByRole("button", { name: /सभी कंप्यूटर/ }).press("Enter");
    const pick = button(page, host + " पर बदलें");
    await expect(pick).toBeVisible();
    expect(await pick.evaluate((el) => el.getBoundingClientRect().right)).toBeLessThanOrEqual(390);
    await pick.press("Enter");
    await expect(page.getByRole("dialog")).toHaveCount(0);
  };
  windows.fail();
  await choose();
  await expect(editor(page)).toHaveValue("स्थानीय ड्राफ़्ट");
  await button(page, "यहीं खोलें").click();
  await expect(page.getByRole("button", { name: /सभी कंप्यूटर/ })).toContainText(host);
  await page.goBack();
  await expect(editor(page)).toHaveValue("स्थानीय ड्राफ़्ट");
  const devices = (await fresh.call("devices.list", {})) as { name: string; id: string }[];
  await fresh.call("devices.revoke", { id: devices.find((d) => d.name === "Desk")!.id });
  await choose();
  await expect(page.getByText(/वह कंप्यूटर नहीं खुल सका/).first()).toBeVisible();
  await expect(editor(page)).toHaveValue("स्थानीय ड्राफ़्ट");
  expect(windows.opened).toHaveLength(0);
  expect(windows.requests.filter((args) => !("action" in args))).toHaveLength(1);
  expect(await app.call("conversations.list", {}, here)).toEqual([]);
  expect(await fresh.call("conversations.list", {}, there)).toEqual([]);
});

test("a browser does not advertise or invoke desktop windows", async ({ app, page }) => {
  const ws = await app.workspace("Print room");
  await app.open(page, "/chat/new", ws);
  await editor(page).fill("Browser draft");
  await editor(page).press("Control+Shift+Digit2");
  await expect(editor(page)).toHaveValue("Browser draft");
  await expect(page.getByRole("button", { name: /All computers/ })).toHaveCount(0);
  expect(page.context().pages()).toHaveLength(1);
});

test("a desk that loses access cannot be focused with an earlier grant", async ({ app, fresh, page }) => {
  const { there } = await computers(page, app, fresh, "member");
  const windows = await shell(page);
  await page.goto(desktop + "/chat/new");
  await editor(page).fill("Draft kept on this computer");
  const remote = page.getByRole("navigation", { name: "Computers", exact: true }).getByRole("button").nth(1);
  await remote.click();
  await expect.poll(() => windows.opened.length).toBe(1);
  const other = windows.opened[0]!;
  await expect(other.getByRole("link", { name: /Studio.*Reviews work/ })).toBeVisible();
  const before = windows.bound.get(other)!;
  const devices = (await fresh.call("devices.list", {})) as { id: string; name: string }[];
  const id = devices.find((d) => d.name === "Desk")!.id;
  await fresh.call("devices.set_role", { id, role: "viewer", workspaces: [there] });
  await expect
    .poll(
      () => {
        const next = windows.bound.get(other);
        return next?.key === before.key && next.access !== before.access;
      },
      { timeout: 15000 },
    )
    .toBe(true);
  await page.bringToFront();
  await remote.click();
  await expect.poll(() => windows.focused.at(-1) === other).toBe(true);
  await fresh.call("devices.revoke", { id });
  await expect(other.getByRole("heading", { name: /does not know this device/ })).toBeVisible({
    timeout: 15000,
  });
  await expect.poll(() => windows.bound.has(other)).toBe(false);
  await page.bringToFront();
  await remote.click();
  await expect(page.getByText(/Could not open that computer/).first()).toBeVisible();
  expect(windows.focused).toHaveLength(1);
  expect(windows.opened).toHaveLength(1);
  await expect(editor(page)).toHaveValue("Draft kept on this computer");
  await expect(other.locator("body")).not.toContainText(/Studio|Private assistant|Draft kept/);
});

test("forgetting a computer during window startup leaves a chooser with no remote work", async ({
  app,
  fresh,
  page,
}) => {
  const { host } = await computers(page, app, fresh, "member");
  const windows = await shell(page, async () => {
    await page.evaluate((id) => {
      const saved = JSON.parse(localStorage.getItem("chausar.servers")!);
      saved.servers = saved.servers.filter((s: { id: string }) => s.id !== id);
      localStorage.setItem("chausar.servers", JSON.stringify(saved));
      window.dispatchEvent(
        new StorageEvent("storage", { key: "chausar.servers", storageArea: localStorage }),
      );
    }, host);
  });
  await page.goto(desktop + "/chat/new");
  await editor(page).fill("Draft before closure");
  await page.getByRole("navigation", { name: "Computers", exact: true }).getByRole("button").nth(1).click();
  await expect.poll(() => windows.opened.length).toBe(1);
  const other = windows.opened[0]!;
  await expect(other.getByRole("heading", { name: "Choose a computer" })).toBeVisible();
  await expect(button(other, "This computer")).toBeVisible();
  await expect(other.locator("body")).not.toContainText(/Studio|Private assistant|Draft before closure/);
  await expect(editor(other)).toHaveCount(0);
  await expect(editor(page)).toHaveValue("Draft before closure");
  expect(windows.bound.has(other)).toBe(false);
});
