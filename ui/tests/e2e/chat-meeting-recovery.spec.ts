import { createServer } from "node:http";
import { expect, KEYS, test } from "./fixtures";
import { listenLocal } from "./loopback";

const first = "8244aaf8-4a94-442f-8697-8dadab9dedb6";
const second = "fc2dbba8-68a7-4240-b254-099057f27baf";
const link = "https://meet.google.com/abc-defg-hij";

test("a lost join can be verified, left and reviewed again without a duplicate", async ({ page, fresh }) => {
  test.setTimeout(90_000);
  const ws = await fresh.workspace("Paper airships");
  await fresh.call("providers.connect", { id: "openai", key: KEYS.good });
  const button = (name: string) => page.getByRole("button", { name, exact: true });
  const open = async () => {
    await button("Tools").click();
    await page.getByRole("menuitem", { name: "Meeting notes", exact: true }).click();
    await button("Online meetings").click();
  };
  const approve = async () => {
    await expect(button("Join meeting")).toBeDisabled();
    await page.getByRole("checkbox", { name: /Everyone has agreed/ }).click();
    await expect(button("Join meeting")).toBeDisabled();
    await page.getByRole("checkbox", { name: /approve the Recall.ai charges/ }).click();
    await button("Join meeting").click();
  };
  const posts: string[] = [];
  let metadata: unknown;
  let phase = "in_waiting_room";
  const server = createServer(async (req, res) => {
    const path = req.url!;
    function send(body: unknown, status = 200) {
      res.writeHead(status, { "content-type": "application/json" });
      res.end(JSON.stringify(body));
    }
    if (req.headers.authorization !== "fixture-only") return send({}, 401);
    if (req.method === "POST") {
      posts.push(path);
      if (path === "/api/v1/bot/") {
        let body = "";
        for await (const chunk of req) body += chunk;
        if (metadata) return send({ id: second }, 201);
        metadata = JSON.parse(body).metadata;
        return send({}, 502);
      }
      if (path === "/api/v1/bot/" + first + "/leave_call/") {
        phase = "call_ended";
        return send({});
      }
    }
    if (path.startsWith("/api/v1/bot/?metadata__chausar_check=")) return send({ results: [] });
    if (path === "/api/v1/bot/" + first + "/")
      return send({
        id: first,
        metadata,
        meeting_url: { platform: "google_meet", meeting_id: "abc-defg-hij" },
        status_changes: [{ code: phase }],
      });
    if (path === "/api/v1/bot/" + second + "/")
      return send({
        id: second,
        metadata,
        meeting_url: "https://meet.google.com/xxx-xxxx-xxx",
        status_changes: [],
      });
    send({}, 404);
  });
  try {
    const base = "http://127.0.0.1:" + (await listenLocal(server, 0));
    await fresh.call(
      "connections.start",
      {
        connector: "recall",
        config: { base_url: base },
        values: { region: "local-test", token: "fixture-only" },
      },
      ws,
    );
    await fresh.open(page, "/", ws);
    await page.locator("textarea[data-message]").first().fill(link);
    await button("Invite Chausar to Google Meet").click();
    const input = page.getByRole("textbox", { name: "Meeting link" });
    await button("Review meeting").click();
    await approve();
    const unconfirmed = page.getByRole("button", { name: /Google Meet .*Unconfirmed/ });
    await expect(unconfirmed).toBeVisible();
    await button("Review meeting").click();
    await expect(button("Join meeting")).toHaveCount(0);
    await unconfirmed.click();
    await expect(page.getByRole("textbox", { name: "Recall.ai bot ID" })).toBeVisible();
    expect(posts).toEqual(["/api/v1/bot/"]);
    const [visit] = (await fresh.call("meetings.list", {}, ws)) as { id: string }[];
    await fresh.call("receipts.settle", { id: visit!.id, happened: true }, ws);
    await page.reload();
    await open();
    await unconfirmed.click();
    const bot = page.getByRole("textbox", { name: "Recall.ai bot ID" });
    const verify = button("Verify and link participant");
    await expect(verify).toBeDisabled();
    await bot.fill(second);
    await verify.click();
    await expect(page.getByText(/could not verify this participant/)).toBeVisible();
    await expect(button("Leave meeting")).toHaveCount(0);
    await bot.fill(first);
    await verify.click();
    await expect(page.getByText("Recall.ai participant " + first)).toBeVisible();
    await button("Check status").click();
    await expect(page.getByText(/Waiting for the host/)).toBeVisible();
    await button("Leave meeting").click();
    await expect(page.getByText(/Leave requested/)).toBeVisible();
    await button("Online meetings").click();
    await input.fill(link);
    await button("Review meeting").click();
    await expect(page.getByText(/Check its status first/)).toBeVisible();
    await expect(button("Join meeting")).toHaveCount(0);
    await page.getByRole("button", { name: /Google Meet ·/ }).click();
    await button("Check status").click();
    await expect(page.getByText(/Left the meeting/)).toBeVisible();
    await button("Online meetings").click();
    await input.fill(link);
    await button("Review meeting").click();
    await approve();
    await expect(page.getByText("Recall.ai participant " + second)).toBeVisible();
    expect(posts).toEqual(["/api/v1/bot/", "/api/v1/bot/" + first + "/leave_call/", "/api/v1/bot/"]);
    expect(fresh.ai.turns).toHaveLength(0);
  } finally {
    server.close();
    server.closeAllConnections();
  }
});
