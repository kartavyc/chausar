import { expect, test } from "./fixtures";

test("the GitHub preset waits for the owner and shows only the pinned verification page", async ({
  app,
  page,
}) => {
  const workspace = await app.workspace("Device sign-in");
  const opened: string[] = [];
  const starts: string[] = [];
  const cancelled: string[] = [];
  const polls: string[] = [];
  const unexpected: string[] = [];
  const verify = "https://github.com/login/device";
  const handle = (n: number) => String(n).padStart(32, "0");
  await page.exposeFunction("recordGitHubTab", (url: string) => opened.push(url));
  await page.addInitScript(() => {
    window.open = (url) => {
      void (window as unknown as { recordGitHubTab(s: string): void }).recordGitHubTab(String(url));
      return null;
    };
  });
  // Real local engine for the directory, workspace, roles and account. Stop
  // every operation capable of reaching GitHub at the socket boundary.
  await page.routeWebSocket("**/rpc", (socket) => {
    const local = socket.connectToServer();
    socket.onMessage((frame) => {
      const { id, op, input } = JSON.parse(String(frame));
      const reply = (ok: unknown) => socket.send(JSON.stringify({ id, ok }));
      if (op === "mcp.device_start") {
        starts.push(input.id);
        const n = starts.length;
        return reply({
          attempt: handle(n),
          verification_uri: n === 1 ? verify + "?redirect=outside" : verify,
          user_code: "TEST-CODE",
          expires_in: n === 3 ? 1 : 60,
          interval: n === 3 ? 5 : 1,
        });
      }
      if (op === "mcp.device_cancel") {
        cancelled.push(input.attempt);
        return reply({});
      }
      if (op === "mcp.device_poll") {
        polls.push(input.attempt);
        if (input.attempt === handle(4)) return reply({ status: "denied" });
        if (input.attempt === handle(5))
          return reply(
            polls.filter((x) => x === handle(5)).length === 1
              ? { status: "pending", interval: 1 }
              : { status: "authorized" },
          );
        return reply({ status: "pending", interval: 5 });
      }
      if (op === "mcp.sign_in" || op === "mcp.test") {
        unexpected.push(op);
        return reply({});
      }
      local.send(frame);
    });
    local.onMessage((frame) => socket.send(frame));
  });
  await app.open(page, "/connections", workspace);
  await page.getByRole("button", { name: "MCP tools" }).click();
  await page.getByRole("button", { name: "Browse MCP servers" }).click();
  const directory = page.getByRole("dialog");
  await directory.getByLabel("Find an app").fill("GitHub");
  await directory.getByRole("button", { name: "Connect GitHub", exact: true }).click();
  const panel = page.getByRole("complementary", { name: "Details" });
  const button = (name: string) => panel.getByRole("button", { name, exact: true });
  await expect(panel.getByText("https://api.githubcopilot.com/mcp/")).toBeVisible();
  await expect(panel.getByText(/private ones/)).toBeVisible();
  await expect(button("Get a GitHub code")).toBeDisabled();
  await panel.getByLabel("GitHub OAuth app client ID").fill("fixture-app");
  expect(starts).toEqual([]);
  await button("Get a GitHub code").click();
  await expect(panel.getByRole("alert")).toContainText("Could not sign in to GitHub");
  await expect(panel.getByText("TEST-CODE")).toHaveCount(0);
  await button("Get a new code").click();
  await expect(panel.getByText(verify, { exact: true })).toBeVisible();
  await expect(panel.getByText("TEST-CODE")).toBeVisible();
  expect(opened).toEqual([]);
  await button("Open GitHub").click();
  await expect.poll(() => opened).toEqual([verify]);
  await button("Cancel").click();
  await expect(panel.getByText("TEST-CODE")).toHaveCount(0);
  await expect.poll(() => cancelled).toContain(handle(2));
  await button("Get a new code").click();
  await expect(panel.getByText("The GitHub code expired.")).toBeVisible();
  expect(polls).not.toContain(handle(3));
  await button("Get a new code").click();
  await expect(panel.getByText("GitHub access was denied.")).toBeVisible();
  await button("Get a new code").click();
  await expect(panel.getByText("Signed in", { exact: true })).toBeVisible();
  await expect(panel.getByText("TEST-CODE")).toHaveCount(0);
  expect(polls.slice(-2)).toEqual([handle(5), handle(5)]);
  const servers = (await app.call("mcp.list", {}, workspace)) as { id: string }[];
  expect(servers).toHaveLength(1);
  expect(starts).toEqual(Array(5).fill(servers[0]!.id));
  expect(unexpected).toEqual([]);
  expect(opened).toEqual([verify]);
});
