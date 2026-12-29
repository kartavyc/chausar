import { existsSync } from "node:fs";
import { join } from "node:path";
import { expect, test, type Page } from "@playwright/test";
import type { Provider } from "../../src/contracts";

const origin = "http://127.0.0.1:46963";
const dist = process.env.CHAUSAR_UI ?? new URL("../../dist", import.meta.url).pathname;
const workspace = {
  id: "ws_sample",
  name: "Sample workshop",
  kind: "business",
  state: "active",
  timezone: "Asia/Kolkata",
  currency: "INR",
  settings: {},
};
const program: Provider = {
  id: "sample-program",
  name: "Sample program",
  kind: "program",
  connected: false,
  custom: false,
  default: false,
  state: "off",
  models: [],
  limits: [],
  hosts: [],
  works_here: false,
  work_revision: "reviewed-program",
  before_connect:
    'Connecting starts Sample program and sends it one message: "This is a connection test. Reply with the single word: ready" Chausar cannot limit it on this computer, so it runs with the same access to your files as you have.',
  note: "Sample program has tools of its own, and Chausar cannot limit them on this computer. It can open, change and send anything you can, and it may not ask you first. It does no work for a business until you allow that.",
};
const changes = ["providers.connect", "providers.allow_work", "providers.disconnect", "providers.sign_in"];
type Language = "en" | "hi";
type Request = { id: number; token?: string; op: string; input: Record<string, unknown>; workspace?: string };

/** Uses the desktop tests' in-process RPC pattern, with no server or AI process. */
async function openFirstSetup(page: Page, language: Language) {
  let current = program;
  let seq = 0;
  let refuseFirst = true;
  const writes: Request[] = [];
  await page.addInitScript((lang) => {
    localStorage.setItem("chausar.prefs", JSON.stringify({ language: lang }));
  }, language);
  await page.route("**/*", (route) => {
    const url = new URL(route.request().url());
    if (url.origin !== origin) return route.abort();
    const path = join(dist, url.pathname);
    return route.fulfill({
      path: url.pathname.includes(".") && existsSync(path) ? path : join(dist, "index.html"),
    });
  });
  await page.routeWebSocket(/.*/, (socket) => {
    if (socket.url() !== `${origin.replace("http", "ws")}/rpc`) return socket.close();
    socket.onMessage((message) => {
      const req = JSON.parse(String(message)) as Request;
      const send = (ok: unknown) => socket.send(JSON.stringify({ id: req.id, ok }));
      const error = (code: string, message: string) =>
        socket.send(JSON.stringify({ id: req.id, error: { code, message } }));
      const publish = () => {
        send(current);
        socket.send(
          JSON.stringify({
            event: {
              seq: ++seq,
              workspace_id: null,
              topic: "providers",
              kind: "updated",
              entity_id: program.id,
              data: {},
            },
          }),
        );
      };
      if (req.token) return socket.send(JSON.stringify({ hello: { seq, version: "fixture" } }));
      if (changes.includes(req.op)) writes.push(req);
      switch (req.op) {
        case "system.operations":
          return send(
            ["workspaces.list", "people.me", "providers.list", "providers.detect", ...changes].map(
              (name) => ({
                name,
              }),
            ),
          );
        case "workspaces.list":
          return send([workspace]);
        case "people.me":
          return send({ role: "owner", host_owner: true });
        case "providers.list":
        case "providers.detect":
          return send([current]);
        case "providers.connect":
          if (
            req.input.id !== program.id ||
            req.input.agreed !== true ||
            req.input.reviewed_access !== current.before_connect
          )
            return error("not_allowed_now", "The test program requires explicit agreement.");
          if (refuseFirst) {
            refuseFirst = false;
            return error("unavailable", "Fixture connection failed.");
          }
          current = { ...program, connected: true, state: "unhealthy" };
          return publish();
        case "providers.allow_work":
          if (!current.connected || req.workspace !== workspace.id)
            return error("not_allowed_now", "The connection is unavailable in this workspace.");
          current = { ...current, works_here: req.input.allowed === true };
          return publish();
        case "providers.disconnect":
          current = program;
          return publish();
        default:
          return send([]);
      }
    });
  });
  await page.goto(`${origin}/#token=fixture`);
  return { writes };
}

const words = {
  en: {
    overview: "What Chausar asks you to approve",
    defaults: "It asks before sending, publishing, spending money, deleting or changing permissions.",
    use: "Use it Sample program",
    title: "Before you connect Sample program",
    risk: "it may not ask you first",
    yes: "Agree and connect",
    no: "Cancel",
    allow: "Let it work for this business",
    grant: "Allow for this business",
    more: "More for Sample program",
    stop: "Stop using it",
  },
  hi: {
    overview: "Chausar किन कामों के लिए आपसे मंज़ूरी माँगता है",
    defaults: "कुछ भेजने, प्रकाशित करने, पैसे खर्च करने, मिटाने या अनुमतियाँ बदलने से पहले वह आपसे पूछता है।",
    use: "इसे इस्तेमाल करें Sample program",
    title: "Sample program जोड़ने से पहले",
    risk: "आपसे पहले पूछे बिना",
    yes: "ठीक है, जोड़ें",
    no: "रद्द करें",
    allow: "इसे इस कारोबार का काम करने दें",
    grant: "इस कारोबार के लिए अनुमति दें",
    more: "Sample program के लिए और",
    stop: "इस्तेमाल बंद करें",
  },
};

test.use({ viewport: { width: 1440, height: 900 } });
for (const language of ["en", "hi"] as const) {
  test(`first setup asks again after cancellation, failure and disconnect (${language})`, async ({
    page,
  }) => {
    const { writes } = await openFirstSetup(page, language);
    const text = words[language];
    const row = page.getByRole("listitem").filter({ hasText: program.name });
    const use = row.getByRole("button", { name: text.use, exact: true });
    const review = page.getByRole("dialog", { name: text.title });
    const cancel = review.getByRole("button", { name: text.no, exact: true });
    const agree = review.getByRole("button", { name: text.yes, exact: true });
    const connect = {
      op: "providers.connect",
      input: { id: program.id, agreed: true, reviewed_access: program.before_connect },
    };
    const decisions = () => writes.map(({ op, input }) => ({ op, input }));

    const overview = page.getByRole("region", { name: text.overview });
    await expect(overview.getByText(text.defaults, { exact: false })).toBeHidden();
    await overview.locator("summary").press("Enter");
    await expect(overview.getByText(text.defaults, { exact: false })).toBeVisible();
    await expect(review).toHaveCount(0);
    await use.press("Enter");
    await expect(review).toContainText(text.risk);
    await expect(review).toContainText("This is a connection test");
    await expect(cancel).toBeFocused();
    await cancel.press("Escape");
    await expect(review).toHaveCount(0);
    await expect(use).toBeFocused();
    expect(decisions()).toEqual([]);

    await use.click();
    await agree.click();
    await expect(row.getByRole("alert")).toHaveText("Fixture connection failed.");
    await use.click();
    await expect(review).toBeVisible();
    await cancel.click();
    expect(decisions()).toEqual([connect]);

    await use.click();
    await agree.click();
    const allow = row.getByRole("switch", { name: text.allow });
    await expect(allow).toBeVisible();
    await expect(allow).not.toBeChecked();
    expect(decisions()).toEqual([connect, connect]);
    await allow.click();
    const access = page.getByRole("dialog").filter({ hasText: workspace.name });
    await expect(access).toContainText(text.risk);
    await expect(access.getByRole("button", { name: text.no })).toBeFocused();
    await page.keyboard.press("Escape");
    await expect(allow).not.toBeChecked();
    expect(decisions()).toEqual([connect, connect]);
    await allow.click();
    await access.getByRole("button", { name: text.grant }).click();
    await expect(allow).toBeChecked();
    await allow.click();
    await expect(allow).not.toBeChecked();
    expect(decisions().slice(2)).toEqual([
      {
        op: "providers.allow_work",
        input: { id: program.id, allowed: true, reviewed: program.work_revision },
      },
      { op: "providers.allow_work", input: { id: program.id, allowed: false } },
    ]);

    await row.getByRole("button", { name: text.more, exact: true }).click();
    await page.getByRole("menuitem", { name: text.stop, exact: true }).click();
    await page.getByRole("dialog").getByRole("button", { name: text.stop, exact: true }).click();
    await expect(use).toBeVisible();
    const disconnected = [...decisions()];
    expect(disconnected.at(-1)).toEqual({ op: "providers.disconnect", input: { id: program.id } });
    await use.click();
    await expect(review).toBeVisible();
    await cancel.click();
    expect(decisions()).toEqual(disconnected);
    await use.click();
    await agree.click();
    await expect(allow).toBeVisible();
    await expect(allow).not.toBeChecked();
    expect(decisions()).toEqual([...disconnected, connect]);
  });
}
