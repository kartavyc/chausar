import { expect, test, type Stage } from "./fixtures";
import type { Conversation, NoticeLine, NoticesNow } from "../../src/contracts";

async function setup(app: Stage) {
  const here = await app.workspace("Private office");
  const ws = await app.workspace("Shared studio");
  await app.call(
    "briefings.settings_save",
    {
      morning: false,
      morning_at: "08:00",
      evening: false,
      evening_at: "18:00",
      quiet_from: "00:00",
      quiet_to: "00:00",
    },
    ws,
  );
  const chat = (await app.call(
    "conversations.create",
    { title: "Confidential project name" },
    ws,
  )) as Conversation;
  const level = (notify: string) => app.call("agents.update", { id: chat.agent_ids[0], notify }, ws);
  const ask = (text: string) => app.call("messages.send", { conversation_id: chat.id, text }, ws);
  const notices = async (space = ws) =>
    ((await app.call("notices.list", {}, space)) as NoticesNow).list.filter((n) =>
      n.kind.startsWith("agent_"),
    );
  await level("everything");
  return { here, ws, chat, level, ask, notices };
}

test("the Mac opens only the original space and rechecks an alert on click", async ({ page, app }) => {
  const { here, ws, chat, level, ask, notices } = await setup(app);
  await ask("Ask me which colour");
  await expect
    .poll(notices)
    .toEqual([expect.objectContaining({ kind: "agent_help", path: "/chat/" + chat.id })]);
  const [notice] = await notices();
  expect(JSON.stringify(notice)).not.toMatch(/sweet boxes|colour|Confidential/);
  expect(await notices(here)).toEqual([]);
  await level("nothing");
  expect(await notices()).toEqual([]);

  await page.addInitScript(() => {
    let pending: unknown = null;
    let listener: null | (() => void) = null;
    Object.assign(window, {
      __TAURI__: {
        event: {
          listen: async (event: string, fn: () => void) => {
            if (event === "notice-clicked") listener = fn;
            return () => {
              if (listener === fn) listener = null;
            };
          },
        },
        core: {
          invoke: async (name: string) => {
            if (name !== "take_notice") throw Error("unsupported");
            const click = pending;
            pending = null;
            return click;
          },
        },
      },
      noticeReady: () => !!listener,
      clickNotice: (target: unknown, mismatch: boolean) => {
        if (!listener) throw Error("No listener");
        const server = JSON.parse(localStorage.getItem("chausar.servers")!).servers[0];
        window.__CHAUSAR__ = mismatch ? { ...server, token: "different test login" } : server;
        pending = target;
        listener();
      },
    });
  });
  await app.open(page, "/agents", here);
  await page.waitForFunction(() => (window as unknown as { noticeReady: () => boolean }).noticeReady());
  const click = (line: NoticeLine, mismatch = false) =>
    page.evaluate(
      ({ line, ws, mismatch }) => {
        const { at, key, kind, things } = line;
        (window as unknown as { clickNotice: (target: unknown, mismatch: boolean) => void }).clickNotice(
          { workspace_id: ws, key, kind, revision: things[0], at, path: "//invalid.test" },
          mismatch,
        );
      },
      { line, ws, mismatch },
    );
  await click(notice!);
  await expect(
    page.getByText("This update is no longer available. Check Home for current work.", { exact: true }),
  ).toBeVisible();
  await expect(page).toHaveURL(/\/agents$/);
  await level("needs_you");
  await click(notice!, true);
  await expect(
    page.getByText("This notice came from this computer. Switch back to its server to see your work.", {
      exact: true,
    }),
  ).toBeVisible();
  await expect(page).toHaveURL(/\/agents$/);
  await click(notice!);
  await expect(page).toHaveURL(app.url + "/chat/" + chat.id);
  await expect(page.getByRole("button", { name: /Who can read this chat/ })).toContainText("Shared studio");
  await expect(page.getByText("Which colour for the sweet boxes?").first()).toBeVisible();
});

test("browser notices hide work, honor the agent level and open the unread reply once", async ({
  page,
  app,
}) => {
  const { here, ws, chat, level, ask, notices } = await setup(app);
  await page.addInitScript(() => {
    localStorage.setItem(
      "chausar.prefs",
      JSON.stringify({ desktopNotices: true, noticePreviews: false, finishedSound: true }),
    );
    const alerts: { title: string; body: string; onclick?: () => void }[] = [];
    Object.assign(window, {
      alerts,
      Notification: class {
        static permission = "granted";
        title: string;
        body: string;
        silent?: boolean | null;
        constructor(title: string, opts: NotificationOptions) {
          this.silent = opts.silent;
          this.title = title;
          this.body = opts.body ?? "";
          alerts.push(this);
        }
        close() {}
      },
    });
    document.hasFocus = () => false;
  });
  await level("needs_you");
  await app.open(page, "/agents", here);
  await ask("A private chat message");
  await expect
    .poll(() => app.call("runs.list", { conversation_id: chat.id }, ws))
    .toContainEqual(expect.objectContaining({ state: "done" }));
  expect(await notices()).toEqual([]);
  const alerts = () =>
    page.evaluate(() =>
      (window as unknown as { alerts: { title: string; body: string; silent: boolean }[] }).alerts.map(
        ({ title, body, silent }) => ({
          silent,
          title,
          body,
        }),
      ),
    );
  expect(await alerts()).toEqual([]);
  await app.call("conversations.read", { id: chat.id }, ws);
  await level("everything");
  expect(await notices()).toEqual([]);
  await ask("A second private chat message");
  await expect
    .poll(notices)
    .toEqual([expect.objectContaining({ kind: "agent_done", path: "/chat/" + chat.id })]);
  await expect
    .poll(alerts)
    .toEqual([{ title: "Chausar", body: "Open Chausar to see the update.", silent: false }]);
  await page.evaluate(() =>
    (window as unknown as { alerts: { onclick: () => void }[] }).alerts[0]!.onclick(),
  );
  await expect(page).toHaveURL(app.url + "/chat/" + chat.id);
  await expect(page.getByRole("button", { name: /Who can read this chat/ })).toContainText("Shared studio");
  expect(await alerts()).toHaveLength(1);
});
