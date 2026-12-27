import type { Agent, Conversation, WebRoutine } from "../../src/contracts";
import { test, expect } from "./fixtures";
test("an event starts one run only after review, through the right filters and current secret", async ({
  app,
  page,
}, info) => {
  const ws = await app.workspace("Enquiries");
  const routines = () => app.call("routines.webhooks", {}, ws) as Promise<WebRoutine[]>;
  await app.open(page, "/routines", ws);
  await page.getByText("From apps", { exact: true }).click();
  await page.getByRole("button", { name: "Start from another app" }).click();
  const dialog = page.getByRole("dialog");
  const button = (name: string) => dialog.getByRole("button", { name, exact: true });
  await dialog.getByLabel("Routine name").fill("Enquiries from the website");
  await dialog
    .getByRole("textbox", { name: "What should the agent do?" })
    .fill("Summarise the enquiry. Draft a short reply.");
  await button("Add filter").click();
  await dialog.getByLabel("Matches text").fill("lead.created");
  await button("Add filter").click();
  await dialog.getByLabel("Event field").last().fill("data.city");
  await dialog.getByLabel("Matches text").last().fill("Pune");
  await expect
    .poll(async () =>
      dialog
        .getByLabel("Matches text")
        .last()
        .evaluate(
          (input) =>
            input.getBoundingClientRect().bottom <
            input.closest('[role="dialog"]')!.querySelector("footer")!.getBoundingClientRect().top,
        ),
    )
    .toBe(true);
  await page.screenshot({ path: info.outputPath("edit.png"), animations: "disabled" });
  await button("Save draft").click();
  await expect(button("Get secret")).toBeVisible();
  const [first] = await routines();
  expect(first).toMatchObject({ enabled: false, configured: false });
  await button("Get secret").click();
  await expect(button("Hide secret")).toBeVisible();
  const key = async () =>
    (
      (await app.call(
        "workflows.hook_secret",
        { workflow_id: first!.id, node_id: "incoming_event" },
        ws,
      )) as { secret: string }
    ).secret;
  const original = await key();
  const post = async (secret: string, type = "lead.created", city = "Pune") =>
    fetch(app.url + first!.path, {
      method: "POST",
      headers: {
        "content-type": "application/json",
        authorization: "Bearer " + secret,
        "idempotency-key": "enquiry-1",
      },
      body: JSON.stringify({ type, data: { city, id: "local-1" } }),
    });
  expect((await post(original)).status).toBe(404);
  await button("Hide secret").click();
  expect(await page.locator("body").textContent()).not.toContain(original);
  await page.setViewportSize({ width: 390, height: 844 });
  await page.screenshot({ path: info.outputPath("review.png"), animations: "disabled" });
  await button("Switch on").click();
  await expect(button("Pause")).toBeVisible();
  expect((await post("unrecognised")).status).toBe(401);
  expect(await (await post(original, "order.created")).json()).toMatchObject({ filtered: true });
  expect(await (await post(original, "lead.created", "pune")).json()).toMatchObject({ filtered: true });
  await button("Replace secret").click();
  await button("Replace secret").click();
  await expect(button("Hide secret")).toBeVisible();
  const next = await key();
  expect(next).not.toBe(original);
  expect((await post(original)).status).toBe(401);
  await button("Hide secret").click();
  expect((await post(next)).status).toBe(202);
  expect(await (await post(next)).json()).toMatchObject({ duplicate: true });
  await button("Edit").click();
  await dialog.getByLabel("Matches text").last().fill("Mysuru");
  await button("Save draft").click();
  await expect(button("Publish changes")).toBeVisible();
  expect(await (await post(next, "lead.created", "Mysuru")).json()).toMatchObject({ filtered: true });
  expect((await routines())[0]?.path).toBe(first?.path);
  await expect(app.call("routines.webhook_draft", first!.draft, ws)).rejects.toThrow();
  await button("Publish changes").click();
  await expect(dialog.getByText("Listening", { exact: true })).toBeVisible();
  expect(await (await post(next)).json()).toMatchObject({ filtered: true });
  expect(await key()).toBe(next);
  await button("Pause").click();
  await expect(button("Switch on")).toBeVisible();
  expect((await post(next, "lead.created", "Mysuru")).status).toBe(404);
  expect(JSON.stringify(await routines())).not.toContain(next);
});

test("a direct chat can draft a routine with a review button but never sees a secret or turns it on", async ({
  app,
  page,
}, info) => {
  const ws = await app.workspace("Website");
  const agents = (await app.call("agents.list", {}, ws)) as Agent[];
  const input = {
    agent_id: agents[0]!.id,
    title: "Review a new lead",
    prompt: "Write a brief.",
    only: [{ path: "type", equals: "lead" }],
  };
  const when = "Draft a routine for each website enquiry.";
  app.ai.turns.push({
    when,
    steps: [
      () => ({ tool: { name: "routines.webhook_draft", input } }),
      () => ({ text: "Review this draft." }),
    ],
  });
  const { id } = (await app.call("conversations.create", { title: "Enquiries" }, ws)) as Conversation;
  await app.call("messages.send", { conversation_id: id, text: when }, ws);
  await app.open(page, "/chat/" + id, ws);
  await expect(page.getByRole("button", { name: "Review event routine" })).toBeVisible();
  await page.screenshot({ path: info.outputPath("chat.png"), animations: "disabled" });
  await page.getByRole("button", { name: "Review event routine" }).click();
  await expect(page.getByRole("dialog")).toContainText(input.title);
  expect(await app.call("routines.webhooks", {}, ws)).toMatchObject([{ enabled: false, configured: false }]);
});
