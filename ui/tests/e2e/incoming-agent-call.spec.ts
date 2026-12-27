import { existsSync } from "node:fs";
import { join } from "node:path";
import { expect, test, type Page, type WebSocketRoute } from "@playwright/test";

const origin = "http://127.0.0.1:46961";
const dist = process.env.CHAUSAR_UI ?? new URL("../../dist", import.meta.url).pathname;
const workspaces = [
  {
    id: "ws_personal",
    name: "Personal",
    kind: "personal",
    state: "active",
    currency: "INR",
    timezone: "Asia/Kolkata",
    settings: {},
  },
  {
    id: "ws_design",
    name: "Design",
    kind: "business",
    state: "active",
    currency: "INR",
    timezone: "Asia/Kolkata",
    settings: {},
  },
];
const offer = {
  id: "ring_design",
  workspace_id: "ws_design",
  conversation_id: "cnv_layout",
  agent_id: "agt_ira",
  agent_name: "Ira",
  reason: "Review the sample layout together",
  remaining_ms: 45_000,
};
type Request = {
  id: number;
  token?: string;
  op?: string;
  input?: Record<string, unknown>;
  workspace?: string;
};
const calls = [
  "voice.incoming_calls",
  "voice.incoming_call_setting",
  "voice.configure_incoming_calls",
  "voice.answer_call",
  "voice.decline_call",
];

/** The browser loads the built UI and contacts only this in-process loopback RPC stand-in. */
function desk() {
  let optedIn = false;
  let ring: typeof offer | null = null;
  let seq = 0;
  const sockets = new Set<WebSocketRoute>();
  const requests: Request[] = [];
  const pickups = new Map<string, () => void>();
  const publish = () => {
    const event = {
      seq: ++seq,
      workspace_id: offer.workspace_id,
      topic: "agent_calls",
      kind: "changed",
      entity_id: offer.id,
      data: {},
    };
    for (const socket of sockets) socket.send(JSON.stringify({ event }));
  };
  const open = async (page: Page, ws: string, language: "en" | "hi" = "en") => {
    await page.addInitScript(
      ({ ws, language }) => {
        localStorage.setItem("chausar.prefs", JSON.stringify({ language, lookedAround: [ws] }));
        sessionStorage.setItem(`chausar.window-workspace.${window.location.host}`, ws);
        let mic = 0;
        Object.defineProperty(window, "testMicRequests", { get: () => mic });
        navigator.mediaDevices.getUserMedia = async () => {
          mic++;
          throw new DOMException("Fixture microphone", "NotAllowedError");
        };
        navigator.mediaDevices.enumerateDevices = async () => [];
        Object.defineProperty(window, "speechSynthesis", {
          value: {
            getVoices: () => [],
            addEventListener: () => {},
            removeEventListener: () => {},
            cancel: () => {},
          },
        });
      },
      { ws, language },
    );
    await page.route("**/*", (route) => {
      const url = new URL(route.request().url());
      if (url.origin !== origin) return route.abort();
      const path = join(dist, url.pathname);
      return route.fulfill({
        path: url.pathname.includes(".") && existsSync(path) ? path : join(dist, "index.html"),
      });
    });
    await page.routeWebSocket(`${origin.replace("http", "ws")}/rpc`, (socket) => {
      socket.onClose(() => sockets.delete(socket));
      socket.onMessage((message) => {
        const req = JSON.parse(String(message)) as Request;
        const send = (ok: unknown) => socket.send(JSON.stringify({ id: req.id, ok }));
        if (req.token) {
          sockets.add(socket);
          return socket.send(JSON.stringify({ hello: { seq, version: "fixture" } }));
        }
        if (!req.op) return send({});
        requests.push(req);
        switch (req.op) {
          case "system.operations":
            return send(
              [
                "workspaces.list",
                "people.me",
                "agents.get",
                "conversations.get",
                "messages.list",
                "messages.send",
                "voice.status",
                "voice.local_status",
                ...calls,
              ].map((name) => ({ name })),
            );
          case "workspaces.list":
            return send(workspaces);
          case "people.me":
            return send({ role: "owner" });
          case "voice.incoming_call_setting":
            return send({ enabled: optedIn });
          case "voice.configure_incoming_calls":
            optedIn = req.input?.enabled === true;
            publish();
            return send({ enabled: optedIn });
          case "voice.incoming_calls":
            return send(optedIn ? ring : null);
          case "voice.answer_call":
            pickups.set(ws, () => {
              const result = ring?.id === req.input?.id ? ring : null;
              if (result) ring = null;
              send(result);
              if (result) publish();
            });
            return;
          case "voice.decline_call": {
            const matched = ring?.id === req.input?.id;
            if (matched) ring = null;
            publish();
            return send(matched);
          }
          case "agents.get":
            return send({ id: offer.agent_id, name: offer.agent_name, state: "active", hidden: false });
          case "conversations.get":
            return send({
              id: offer.conversation_id,
              workspace_id: offer.workspace_id,
              agent_ids: [offer.agent_id],
              kind: "direct",
              state: "open",
              active: [],
            });
          case "voice.status":
            return send({ listen: "openai", ready: true, keep: false, hindi: true, missing: [] });
          case "voice.local_status":
            return send({ listen: "this_computer", ready: false, keep: false, missing: [] });
          case "messages.send":
            return send({ delivery: "queued", message_id: "msg_layout" });
          default:
            return send([]);
        }
      });
    });
    await page.goto(`${origin}/settings/workspace#token=fixture`);
  };
  return {
    open,
    requests,
    pickups,
    ring(ms = offer.remaining_ms) {
      ring = { ...offer, remaining_ms: ms };
      publish();
    },
  };
}

const settings = (page: Page, language: "en" | "hi" = "en") =>
  page.getByRole("switch", {
    name: language === "hi" ? /एजेंट से आने वाली कॉल की अनुमति दें/ : /Allow incoming agent calls/,
  });
const incoming = (page: Page) => page.getByRole("complementary", { name: "Incoming agent call" });
const micRequests = (page: Page) => page.evaluate(() => Reflect.get(window, "testMicRequests"));

test("a cross-workspace call opens the existing voice studio only on the winning screen", async ({
  browser,
  page,
}) => {
  const app = desk();
  const second = await browser.newContext();
  try {
    const other = await second.newPage();
    await app.open(page, "ws_design");
    await app.open(other, "ws_personal");
    await expect(settings(page)).not.toBeChecked();
    await settings(page).click();
    await expect(settings(page)).toBeChecked();
    app.ring();
    await expect(incoming(page)).toContainText(offer.reason);
    await expect(incoming(other)).toContainText("Design");
    await Promise.all([
      page.getByRole("button", { name: "Answer call" }).click(),
      other.getByRole("button", { name: "Answer call" }).click(),
    ]);
    await expect.poll(() => app.pickups.size).toBe(2);
    // Choose the screen that was browsing a different workspace as the winner.
    const winner = app.requests.filter((r) => r.op === "voice.answer_call");
    expect(winner.every((r) => r.workspace === undefined && r.input?.id === offer.id)).toBe(true);
    app.pickups.get("ws_personal")!();
    app.pickups.get("ws_design")!();
    const dialog = (tab: Page) => tab.getByRole("dialog", { name: "Voice mode" });
    const won = other;
    await expect(dialog(won)).toBeVisible();
    await expect(dialog(page)).toHaveCount(0);
    await expect(incoming(page)).toHaveCount(0);
    await expect(incoming(other)).toHaveCount(0);
    await expect(dialog(won)).toContainText("OpenAI transcribes your voice. Charges apply.");
    expect(await Promise.all([micRequests(page), micRequests(other)])).toEqual([0, 0]);
    await dialog(won).getByRole("button", { name: "Type without a mic" }).click();
    const input = dialog(won).getByRole("textbox", { name: "Type a message" });
    await input.fill("Ready to review.");
    await input.press("Enter");
    await expect
      .poll(() => app.requests.find((r) => r.op === "messages.send"))
      .toMatchObject({
        workspace: "ws_design",
        input: { conversation_id: offer.conversation_id, to: [offer.agent_id], text: "Ready to review." },
      });
    expect(await micRequests(won)).toBe(0);
    expect(app.requests.filter((r) => /^voice\.(hear|live_start|live_frames)/.test(r.op ?? ""))).toEqual([]);
  } finally {
    await second.close();
  }
});

test("decline and ring-out clear the offer without opening voice, with Hindi controls", async ({ page }) => {
  const app = desk();
  await app.open(page, "ws_design", "hi");
  await settings(page, "hi").click();
  await expect(settings(page, "hi")).toBeChecked();
  app.ring();
  await page.getByRole("button", { name: "कॉल अस्वीकार करें" }).click();
  await expect(page.getByRole("button", { name: "कॉल उठाएँ" })).toHaveCount(0);
  expect(app.requests.filter((r) => r.op === "voice.decline_call")).toHaveLength(1);
  // A new offer arrives after reconnect. The local deadline also clears it if the expiry event is missed.
  await page.reload();
  app.ring(1000);
  await expect(page.getByRole("button", { name: "कॉल उठाएँ" })).toBeVisible();
  await expect(page.getByRole("button", { name: "कॉल उठाएँ" })).toHaveCount(0);
  expect(await micRequests(page)).toBe(0);
});
