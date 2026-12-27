import { expect, test } from "./fixtures";

test("check review and permission paths without running, editing or publishing", async ({
  page,
  app,
}, info) => {
  const ws = await app.workspace("Review studio");
  const a = (await app.call("agents.create", { name: "Reena", skills: ["@none"] }, ws)) as { id: string };
  const w = (await app.call(
    "workflows.save",
    {
      title: "Review outreach",
      definition: {
        nodes: [
          { id: "s", kind: "trigger", title: "Start request", config: { on: "manual" } },
          { id: "skip", kind: "trigger", title: "Start fast", config: { on: "manual" } },
          {
            id: "work",
            kind: "agent",
            title: "Draft a note",
            config: { prompt: "Draft a note", agent_id: a.id },
          },
          {
            id: "review",
            kind: "human",
            title: "Check the draft",
            config: {
              question: "Share now?",
              deadline: "2h",
              choices: [
                { id: "accept", label: "Share" },
                { id: "stop", label: "Stop" },
              ],
            },
          },
          {
            id: "send",
            kind: "http",
            title: "Send final",
            config: { url: "https://example.com/submit", method: "POST" },
          },
          { id: "exit", kind: "end", title: "Finish", config: { result: "Stopped" } },
        ],
        edges: [
          { from: "s", to: "work" },
          { from: "skip", to: "send" },
          { from: "work", to: "review" },
          { from: "review", port: "accept", to: "send" },
          { from: "review", port: "stop", to: "exit" },
          { from: "review", port: "timeout", to: "exit" },
        ],
        settings: { timeout_minutes: 180 },
      },
    },
    ws,
  )) as { id: string };
  const outgoing: string[] = [];
  page.on("websocket", (socket) => socket.on("framesent", ({ payload }) => outgoing.push(String(payload))));
  await app.open(page, "/workflows/" + w.id, ws);
  const button = (name: string) => page.getByRole("button", { name, exact: true });
  const tab = (name: string) => page.getByRole("radio", { name, exact: true });
  await button("Check workflow").click();
  await expect(page.getByText("6 steps checked")).toBeVisible({});
  await expect(page.getByRole("list", { name: "Connected steps" })).toContainText("Reena");
  await tab("Permissions").click();
  await page.getByText("Path without a human answer").click();
  const actions = page.getByRole("list", { name: "Actions and permissions" });
  await expect(actions.getByRole("button", { name: "Start fast" })).toBeVisible();
  await expect(actions).toContainText("Sends data outside");
  await page.getByRole("combobox", { name: "Follow from" }).click();
  await page.getByRole("option", { name: "Start request" }).click();
  await page.getByText("These paths pass through a human answer").click();
  await expect(actions.getByRole("button", { name: "Check the draft → Share" })).toBeVisible();
  await expect(actions).not.toContainText("Start fast");
  await page.screenshot({ path: info.outputPath("permissions.png") });
  await tab("Stops").click();
  await expect(page.getByText("Stop the run after 180 minutes, including waits.")).toBeVisible();
  await page
    .getByRole("list", { name: "Stop rules" })
    .getByRole("button", { name: /Check the draft/ })
    .click();
  await expect(page.getByRole("textbox", { name: "Name of the step" })).toHaveValue("Check the draft");
  expect(outgoing.join(" ")).toContain("workflows.validate");
  expect(outgoing.join(" ")).not.toMatch(/workflows\.(run|publish|test_run|save)|approvals\.answer/);
});

test("an unresolved tool links to the step on a narrow screen", async ({ app, page }, info) => {
  const ws = await app.workspace("Broken draft");
  const w = (await app.call(
    "workflows.save",
    {
      title: "Unfinished",
      definition: {
        nodes: [
          { id: "s", kind: "trigger", config: { on: "manual" } },
          {
            id: "missing",
            kind: "tool",
            title: "Find client",
            config: { tool: "unavailable.search", input: {} },
          },
        ],
        edges: [{ from: "s", to: "missing" }],
      },
    },
    ws,
  )) as { id: string };
  await page.setViewportSize({ width: 390, height: 844 });
  await app.open(page, "/workflows/" + w.id, ws);
  await page.getByRole("button", { name: "Check workflow", exact: true }).click();
  await expect(page.getByText("Fix the drawing before relying on these paths.")).toBeVisible({});
  await page.screenshot({ path: info.outputPath("fix.png") });
  await page
    .getByRole("button", { name: /Find client.*Fix this/ })
    .first()
    .click();
  await expect(page.getByRole("textbox", { name: "Name of the step" })).toHaveValue("Find client");
});
