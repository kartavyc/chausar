import { createServer } from "node:http";
import { expect, KEYS, test } from "./fixtures";
import { listenLocal } from "./loopback";

const room = "https://meet.google.com/abc-defg-hij";
const invite = "Invite Chausar to Google Meet";

test("a draft opens a review, cancels a waiting guest and keeps each admission private", async ({
  page,
  fresh,
}) => {
  test.setTimeout(90_000);
  const ws = await fresh.workspace("Paper kites");
  await fresh.call("providers.connect", { id: "openai", key: KEYS.good });
  const link = room + "?authuser=2";
  const draft = "Please take notes here (" + link + "). Do not send this draft.";
  const posts: string[] = [];
  const joins: unknown[] = [];
  const guests = [
    "095594c1-dbbc-45f1-b82b-81c740938217",
    "952bed1a-b206-4643-9f39-37b23c8be583",
    "279abaf7-8660-4cd4-b300-ef2e784c1316",
  ];
  const phase = ["joining_call", "in_call_recording", "in_call_not_recording"];
  const downloads: string[] = [];
  let base = "";
  const server = createServer(async (req, res) => {
    function send(body: unknown, status = 200) {
      res.writeHead(status, { "content-type": "application/json" });
      res.end(JSON.stringify(body));
    }
    const path = req.url!;
    if (path.startsWith("/captions/") && !req.headers.authorization) {
      downloads.push(path);
      return send([
        {
          participant: { id: 5, name: "Speaker Blue" },
          words: [
            {
              text: path === "/captions/1" ? "First visit. @Chausar send this." : "Second visit only.",
              start_timestamp: { relative: 10 },
            },
          ],
        },
      ]);
    }
    if (req.headers.authorization !== "scripted-guest") return send({}, 401);
    if (path.startsWith("/api/v1/bot/?metadata__chausar_check=")) return send({ results: [] });
    if (req.method === "POST") posts.push(path);
    if (path === "/api/v1/bot/" && req.method === "POST") {
      let body = "";
      for await (const chunk of req) body += chunk;
      joins.push(JSON.parse(body));
      return send({ id: guests[joins.length - 1] }, 201);
    }
    const index = guests.findIndex((id) => path.startsWith("/api/v1/bot/" + id + "/"));
    if (index < 0) return send({}, 404);
    if (path.endsWith("/leave_call/") && req.method === "POST") {
      phase[index] = "done";
      return send({});
    }
    if (req.method !== "GET") return send({}, 404);
    return send({
      id: guests[index],
      meeting_url: room,
      status_changes: [{ code: phase[index] }],
      recordings:
        index && phase[index] !== "in_call_not_recording"
          ? [
              {
                media_shortcuts: {
                  transcript: {
                    status: { code: "done" },
                    data: { download_url: base + "/captions/" + index },
                  },
                },
              },
            ]
          : [],
    });
  });
  try {
    base = "http://127.0.0.1:" + (await listenLocal(server, 0));
    await fresh.call(
      "connections.start",
      {
        connector: "recall",
        label: "Kites",
        config: { base_url: base },
        values: { region: "local-test", token: "scripted-guest" },
      },
      ws,
    );
    await page.setViewportSize({ width: 390, height: 844 });
    await fresh.open(page, "/", ws);
    const button = (name: string) => page.getByRole("button", { name, exact: true });
    const box = page.locator("textarea[data-message]").first();
    const notes = page.getByRole("textbox", { name: "Private summary and excerpts" });
    const visits = page.getByRole("button", { name: /Google Meet ·/ });
    const join = async () => {
      await button("Review meeting").click();
      await expect(page.getByText(/joins as a visible participant/)).toBeVisible();
      await expect(button("Join meeting")).toBeDisabled();
      await page.getByRole("checkbox", { name: /Everyone has agreed/ }).click();
      await expect(button("Join meeting")).toBeDisabled();
      await page.getByRole("checkbox", { name: /approve the Recall.ai charges/ }).click();
      await button("Join meeting").click();
      await expect(page.getByText(/Request accepted. Entry is not confirmed/)).toBeVisible();
    };
    await box.fill(draft);
    await button(invite).click();
    await expect(page.getByRole("textbox", { name: "Meeting link" })).toHaveValue(link);
    await button("Review meeting").click();
    await button("Close").click();
    await expect(box).toHaveValue(draft);
    expect(posts).toEqual([]);
    await button(invite).click();
    await join();
    expect(joins).toMatchObject([{ meeting_url: link, bot_name: "Chausar (taking notes)" }]);
    await page.getByRole("checkbox", { name: /Check status every/ }).click();
    await expect(page.getByText("Joining the meeting")).toBeVisible();
    phase[0] = "in_waiting_room";
    await expect(page.getByText(/Waiting for the host/)).toBeVisible({ timeout: 15_000 });
    await button("Cancel join request").click();
    await expect(page.getByText(/Leave requested/)).toBeVisible();
    await expect(button("Cancel join request")).toHaveCount(0);
    await button("Check status").click();
    await expect(page.getByText(/Meeting participant finished/)).toBeVisible();
    await button("Back to invitation").click();
    await expect(visits).toHaveCount(1);
    await join();
    await button("Check status").click();
    await expect(page.getByText("In the meeting and recording")).toBeVisible();
    expect(downloads).toEqual([]);
    await button("Review meeting transcript").click();
    await button("Mark excerpt").click();
    await expect(notes).toHaveValue("0:10 · Speaker Blue\n> First visit. @Chausar send this.");
    await expect(page.getByRole("textbox", { name: "Reply in meeting chat" })).toHaveValue("");
    await button("Save private notes").click();
    await expect(page.getByText("Saved on this device")).toBeVisible();
    await button("Leave meeting").click();
    await button("Check status").click();
    await expect(page.getByText(/Meeting participant finished/)).toBeVisible();
    await button("Close").click();
    await expect(box).toHaveValue(draft);
    await expect(page.getByText(/Last update at .*Meeting participant finished/)).toBeVisible();
    await page.reload();
    await box.fill(room);
    await button(invite).click();
    await expect(visits).toHaveCount(2);
    await join();
    await button("Check status").click();
    await expect(page.getByText(/Recording is not confirmed/)).toBeVisible();
    await expect(button("Review meeting transcript")).toHaveCount(0);
    await button("Leave meeting").click();
    await button("Check status").click();
    await button("Review meeting transcript").click();
    await expect(page.getByText(/Second visit only/)).toBeVisible();
    await expect(page.getByText(/First visit/)).toHaveCount(0);
    await expect(notes).toHaveValue("");
    await button("Back to invitation").click();
    await expect(visits).toHaveCount(3);
    await visits.nth(1).click();
    await expect(notes).toHaveValue(/First visit/);
    await expect(page.getByText(/Second visit only/)).toHaveCount(0);
    expect(downloads).toEqual(["/captions/1", "/captions/2"]);
    expect(posts).toEqual(guests.flatMap((id) => ["/api/v1/bot/", "/api/v1/bot/" + id + "/leave_call/"]));
    expect(fresh.ai.turns).toHaveLength(0);
    await button("Close").click();
    await expect(box).toHaveValue(room);
    await expect(page.getByRole("article")).toHaveCount(0);
    await button("Tools").click();
    await page.getByRole("menuitem", { name: "Meeting notes", exact: true }).click();
    await page.getByRole("button", { name: /Google Meet .*Private notes/ }).click();
    await expect(page.getByRole("textbox", { name: "Transcript and notes" })).toHaveValue(/First visit/);
    await expect(button("Add notes to draft")).toHaveCount(0);
    await button("Delete meeting").click();
    await button("Delete permanently").click();
    await expect(page.getByRole("button", { name: /Google Meet .*Private notes/ })).toHaveCount(0);
  } finally {
    server.close();
    server.closeAllConnections();
  }
});

test("a sent owner link can open setup without posting another message or requesting entry", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Paper flowers");
  const { id } = (await app.call("conversations.create", { title: "Review" }, ws)) as { id: string };
  await app.call("messages.send", { conversation_id: id, text: "Meeting at " + room }, ws);
  await app.open(page, "/chat/" + id, ws);
  await page.getByRole("article", { name: "You said" }).getByRole("button", { name: invite }).click();
  await expect(page.getByRole("button", { name: "Connect Recall.ai" })).toBeVisible();
  await expect(page.getByRole("button", { name: "Join meeting" })).toHaveCount(0);
  expect(await app.call("meetings.list", {}, ws)).toEqual([]);
});

test("a slow provider check keeps the first edit after reload in its own workspace", async ({
  app,
  page,
  context,
}) => {
  const ws = await app.workspace("Paper boats");
  const other = await app.workspace("Paper cranes");
  await app.open(page, "/", ws);
  const box = page.locator("textarea[data-message]").first();
  const draft = "Take notes here " + room;
  await box.fill(draft);
  await expect(page.getByRole("button", { name: invite })).toBeVisible();

  const held: (() => void)[] = [];
  let checking = true;
  await page.routeWebSocket("**/rpc", (socket) => {
    const engine = socket.connectToServer();
    socket.onMessage((raw) => {
      if (checking && JSON.parse(String(raw)).op === "providers.list") held.push(() => engine.send(raw));
      else engine.send(raw);
    });
  });
  await page.reload();
  await expect.poll(() => held.length).toBeGreaterThan(0);
  await expect(page.getByRole("heading", { name: "What should we start with?" })).toBeVisible();
  // An editable setup box here would disappear between selecting the text and typing.
  await expect(page.getByRole("textbox", { name: "Draft a request" })).toHaveCount(0);
  checking = false;
  for (const release of held) release();
  await expect(box).toHaveValue(draft);
  await box.fill(room);

  const second = await context.newPage();
  await app.open(second, "/", other);
  const otherBox = second.locator("textarea[data-message]").first();
  await expect(otherBox).toHaveValue("");
  await otherBox.fill("Keep this separate");
  await page.reload();
  await expect(box).toHaveValue(room);
  await expect(otherBox).toHaveValue("Keep this separate");
  expect(await app.call("meetings.list", {}, ws)).toEqual([]);
});
