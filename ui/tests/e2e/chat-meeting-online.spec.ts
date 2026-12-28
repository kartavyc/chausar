import { readFileSync } from "node:fs";
import { createServer } from "node:http";
import type { Page } from "@playwright/test";
import { expect, KEYS, test } from "./fixtures";
import { listenLocal } from "./loopback";

const bot = "f4ac44bf-d668-4a13-b6b1-8a161dce793f";
const link = "https://meet.google.com/abc-defg-hij";
const button = (page: Page, name: string) => page.getByRole("button", { name, exact: true });

async function online(page: Page, hindi = false) {
  await button(page, hindi ? "टूल" : "Tools").click();
  await page.getByRole("menuitem", { name: hindi ? "बैठक के नोट्स" : "Meeting notes", exact: true }).click();
  await button(page, hindi ? "ऑनलाइन बैठकें" : "Online meetings").click();
}

test("without configured streaming, paid join, reply, leave and speaker review survive reopening", async ({
  page,
  fresh,
}, info) => {
  test.setTimeout(90_000);
  const ws = await fresh.workspace("Paper moon");
  await fresh.call("providers.connect", { id: "openai", key: KEYS.good });
  const posts: { path: string; data: unknown }[] = [];
  let phase = "in_waiting_room";
  let base = "";
  let downloads = 0;
  let otherAccountCalls = 0;
  const server = createServer(async (req, res) => {
    const path = req.url!;
    const send = (v: unknown, code = 200) => {
      res.writeHead(code, { "content-type": "application/json" });
      res.end(JSON.stringify(v));
    };
    if (path === "/words?signature=example" && !req.headers.authorization) {
      downloads++;
      return send([
        {
          participant: { id: 3, name: "Neel Example" },
          words: [{ text: "Order three telescopes.", start_timestamp: { relative: 63.8 } }],
        },
        {
          participant: { id: 4, name: null },
          words: [{ text: "Send this to @team now.", start_timestamp: { relative: 70 } }],
        },
      ]);
    }
    if (req.headers.authorization === "other-account") {
      if (path.startsWith("/api/v1/bot/?metadata__chausar_check=")) return send({ results: [] });
      otherAccountCalls++;
      return send({}, 403);
    }
    if (req.headers.authorization !== "local-test-only") return send({}, 401);
    if (req.method === "POST") {
      let body = "";
      for await (const chunk of req) body += chunk;
      posts.push({ path, data: body ? JSON.parse(body) : null });
      if (path === "/api/v1/bot/") return send({ id: bot, meeting_url: link, status_changes: [] }, 201);
      if (path === "/api/v1/bot/" + bot + "/send_chat_message/") return send({ id: bot });
      if (path === "/api/v1/bot/" + bot + "/leave_call/") {
        phase = "done";
        return send({ id: bot });
      }
    }
    if (path.startsWith("/api/v1/bot/?metadata__chausar_check=")) return send({ results: [] });
    if (path === "/api/v1/bot/" + bot + "/")
      return send({
        id: bot,
        status_changes: [{ code: phase }],
        recordings:
          phase === "done"
            ? [
                {
                  media_shortcuts: {
                    transcript: {
                      status: { code: "done" },
                      data: { download_url: base + "/words?signature=example" },
                    },
                  },
                },
                { media_shortcuts: {} },
              ]
            : [],
      });
    send({}, 404);
  });
  base = "http://127.0.0.1:" + (await listenLocal(server, 0));
  try {
    await fresh.call(
      "connections.start",
      {
        connector: "recall",
        label: "Science club",
        config: { base_url: base },
        values: { region: "local-test", token: "other-account" },
      },
      ws,
    );
    await fresh.call(
      "connections.start",
      {
        connector: "recall",
        label: "Telescope project",
        config: { base_url: base },
        values: { region: "local-test", token: "local-test-only" },
      },
      ws,
    );
    await fresh.open(page, "/", ws);
    const box = page.getByRole("textbox").first();
    await box.fill("Keep my local draft.");
    await online(page);
    await page.getByRole("combobox", { name: "Recall.ai account" }).click();
    await expect(page.getByRole("option", { name: /Science club/ })).toBeVisible();
    await page.getByRole("option", { name: /Telescope project/ }).click();
    await page.getByRole("textbox", { name: "Meeting link" }).fill(link);
    await button(page, "Review meeting").click();
    await expect(page.getByText(/Paying account · Telescope project/)).toBeVisible();
    await expect(page.getByRole("checkbox", { name: "Use real-time captions for this visit" })).toHaveCount(
      0,
    );
    await expect(page.getByText(/keeps speaker captions for 24 hours/)).toBeVisible();
    const join = button(page, "Join meeting");
    await expect(join).toBeDisabled();
    await page.getByRole("checkbox", { name: /Everyone has agreed/ }).click();
    await expect(join).toBeDisabled();
    await page.getByRole("checkbox", { name: /approve the Recall.ai charges/ }).click();
    await button(page, "Edit").click();
    await button(page, "Review meeting").click();
    await expect(join).toBeDisabled();
    expect(posts).toHaveLength(0);
    await page.screenshot({ path: info.outputPath("meeting-consent.png") });
    await page.getByRole("checkbox", { name: /Everyone has agreed/ }).click();
    await page.getByRole("checkbox", { name: /approve the Recall.ai charges/ }).click();
    await join.click();
    await expect(page.getByText("Request accepted. Entry is not confirmed.")).toBeVisible();
    await button(page, "Check status").click();
    await expect(page.getByText(/Waiting for the host/)).toBeVisible();
    await expect(button(page, "Send to everyone")).toHaveCount(0);
    await expect(button(page, "Stop and discard live captions in Chausar")).toHaveCount(0);
    expect(posts).toMatchObject([
      {
        path: "/api/v1/bot/",
        data: {
          meeting_url: link,
          bot_name: "Chausar (taking notes)",
          recording_config: { retention: { type: "timed", hours: 24 } },
        },
      },
    ]);
    expect(posts[0]?.data).not.toHaveProperty("recording_config.realtime_endpoints");
    expect(await fresh.call("meetings.list", {}, ws)).toMatchObject([{ bot, live_captions: false }]);
    await button(page, "Close").click();
    await expect(box).toHaveValue("Keep my local draft.");
    await page.reload();
    await page.setViewportSize({ width: 390, height: 844 });
    await online(page);
    await page.getByRole("button", { name: /Google Meet ·/ }).click();
    phase = "in_call_recording";
    await button(page, "Check status").click();
    const reply = page.getByRole("textbox", { name: "Reply in meeting chat" });
    await reply.fill("First draft");
    const approve = page.getByRole("checkbox", { name: /approve sending/ });
    await approve.click();
    await reply.fill("We are ready.");
    const send = button(page, "Send to everyone");
    await expect(send).toBeDisabled();
    await expect(reply).toBeInViewport();
    expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(390);
    await page.screenshot({ path: info.outputPath("meeting-edited.png") });
    await approve.click();
    await send.click();
    await expect(page.getByText(/Check delivery in the meeting chat/)).toBeVisible();
    expect(posts[1]).toEqual({
      path: "/api/v1/bot/" + bot + "/send_chat_message/",
      data: { to: "everyone", message: "We are ready." },
    });
    await button(page, "Close").click();
    await online(page);
    await page.getByRole("button", { name: /Google Meet ·/ }).click();
    await button(page, "Check status").click();
    await reply.fill("We are ready.");
    await approve.click();
    await send.click();
    await expect(page.getByText(/Nothing was sent again/)).toBeVisible();
    await expect(reply).toHaveValue("We are ready.");
    expect(posts).toHaveLength(2);
    await button(page, "Leave meeting").click();
    await expect(page.getByText(/Leave requested/)).toBeVisible();
    await expect(send).toHaveCount(0);
    await button(page, "Check status").click();
    await expect(page.getByText("Meeting participant finished")).toBeVisible();
    expect(downloads).toBe(0);
    await button(page, "Review meeting transcript").click();
    await expect(page.getByText("1:03 · Neel Example")).toBeVisible();
    await expect(page.getByText("1:10 · Speaker 4")).toBeVisible();
    await expect(page.getByText(/Send this to @team now/)).toBeVisible();
    const file = page.waitForEvent("download");
    await button(page, "Download transcript").click();
    const exported = readFileSync(await (await file).path(), "utf8");
    expect(exported).toContain("Order three telescopes.");
    expect(exported).toMatch(/^Only part of this transcript is available here\./);
    expect(otherAccountCalls).toBe(0);
    expect(downloads).toBe(1);
    expect(posts).toHaveLength(3);
    expect(posts[2]!.path).toBe("/api/v1/bot/" + bot + "/leave_call/");
    expect(fresh.ai.turns).toHaveLength(0);
    await expect(page.getByRole("article")).toHaveCount(0);
    await button(page, "Close").click();
    await expect(box).not.toHaveValue(/telescopes|@team/);
    expect(await fresh.call("meetings.list", {}, await fresh.workspace("Other studio"))).toEqual([]);
  } finally {
    server.close();
    server.closeAllConnections();
  }
});

test("Hindi setup opens the Recall connection without joining", async ({ page, fresh }) => {
  const ws = await fresh.workspace("Paper boats");
  await fresh.call("providers.connect", { id: "openai", key: KEYS.good });
  await page.addInitScript(() => localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi" })));
  await page.setViewportSize({ width: 390, height: 844 });
  await fresh.open(page, "/", ws);
  await online(page, true);
  await button(page, "Recall.ai जोड़ें").click();
  await expect(page.getByText(/ऑनलाइन बैठक में शामिल हों और वक्ताओं के कैप्शन देखें/).first()).toBeVisible();
  await expect(button(page, "कुंजी दर्ज करें")).toBeDisabled();
  await page.getByLabel("Recall.ai कार्यस्थान का नाम").fill("विज्ञान समूह");
  await button(page, "कुंजी दर्ज करें").click();
  await expect(page.getByLabel("Recall का क्षेत्र", { exact: true })).toBeVisible();
  await expect(page.getByLabel("API कुंजी", { exact: true })).toHaveAttribute("type", "password");
  expect(await fresh.call("meetings.list", {}, ws)).toEqual([]);
});
