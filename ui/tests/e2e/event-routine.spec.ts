import type { Agent, Conversation, WebRoutine, WorkflowRunsPage } from "../../src/contracts";
import { outside } from "./research-models";
import { test, expect } from "./fixtures";

// A trace would capture the one-time response, including on a failed assertion.
test.use({ trace: "off" });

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
  const key = () =>
    dialog
      .locator("code")
      .filter({ hasText: /^whsec_/ })
      .innerText();
  const original = await key();
  const setup = { workflow_id: first!.id, node_id: "incoming_event" };
  const refused = async (input: object) =>
    app.call("workflows.hook_secret", input, ws).then(
      () => false,
      () => true,
    );
  expect(await refused(setup)).toBe(true);
  await expect(button("Copy secret")).toBeVisible();
  await expect(dialog.getByText(/Copy this secret now/)).toBeVisible();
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
  await expect(button("Replace secret")).toBeVisible();
  await page.reload();
  await expect(button("Replace secret")).toBeVisible();
  await expect(button("Show secret")).toHaveCount(0);
  await expect(button("Get secret")).toHaveCount(0);
  await expect(dialog.getByText(/If you lost it, replace it/)).toBeVisible();
  expect((await page.content()).includes(original)).toBe(false);
  await button("Replace secret").click();
  await expect(dialog.getByText(/will stop working immediately/)).toBeVisible();
  await button("Cancel").click();
  await expect(button("Confirm replacement")).toHaveCount(0);
  await page.setViewportSize({ width: 390, height: 844 });
  await page.screenshot({ path: info.outputPath("review.png"), animations: "disabled" });
  await button("Switch on").click();
  await expect(button("Pause")).toBeVisible();
  expect((await post("unrecognised")).status).toBe(401);
  expect(await (await post(original, "order.created")).json()).toMatchObject({ filtered: true });
  expect(await (await post(original, "lead.created", "pune")).json()).toMatchObject({ filtered: true });
  const reviewed = (await routines())[0]!.draft.revision;
  await button("Replace secret").click();
  await button("Confirm replacement").click();
  await expect(button("Hide secret")).toBeVisible();
  const next = await key();
  expect(next !== original).toBe(true);
  expect(await refused({ ...setup, renew: true, revision: reviewed })).toBe(true);
  expect(await refused(setup)).toBe(true);
  expect((await post(original)).status).toBe(401);
  await page.evaluate(() => window.dispatchEvent(new Event("blur")));
  await expect(button("Replace secret")).toBeVisible();
  expect((await page.content()).includes(next)).toBe(false);
  const accepted = await post(next);
  expect(accepted.status).toBe(202);
  const { run_id } = (await accepted.json()) as { run_id: string };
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
  await expect(button("Replace secret")).toBeVisible();
  expect(await refused(setup)).toBe(true);
  expect((await page.content()).includes(next)).toBe(false);
  await button("Pause").click();
  await expect(button("Switch on")).toBeVisible();
  expect((await post(next, "lead.created", "Mysuru")).status).toBe(404);
  await page.goto(app.url + "/workflows/runs/" + run_id);
  const main = page.getByRole("main");
  await expect(main).toContainText("A verified web request started this run");
  await expect(main).toContainText("Started on this Chausar server");
  expect((await page.content()).includes(next)).toBe(false);
  for (const read of [
    await routines(),
    await app.call("workflows.runs", { workflow_id: first!.id }, ws),
    await app.call("workflows.get", { id: first!.id }, ws),
    await app.call("workflows.hooks", {}, ws),
    await app.call("activity.list", {}, ws),
    app.ai.seen,
  ]) {
    const text = JSON.stringify(read);
    expect(text.includes(original) || text.includes(next)).toBe(false);
  }
});

test("a direct chat edits a live filter only after review, including across restart", async ({
  app,
  page,
}, info) => {
  test.setTimeout(60000);
  const ws = await app.workspace("Website");
  const restart = async () => {
    await page.goto("about:blank");
    await app.kill();
    await app.restart();
  };
  const agents = (await app.call("agents.list", {}, ws)) as Agent[];
  const input = {
    agent_id: agents[0]!.id,
    title: "Review website activity",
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
  const reviews = page.getByRole("button", { name: "Review event routine" });
  const dialog = page.getByRole("dialog");
  const button = (name: string) => dialog.getByRole("button", { name, exact: true });
  const list = () => app.call("routines.webhooks", {}, ws) as Promise<WebRoutine[]>;
  await expect(reviews).toHaveCount(1);
  await page.screenshot({ path: info.outputPath("chat.png"), animations: "disabled" });
  await reviews.click();
  await expect(dialog).toContainText(input.title);
  expect(await list()).toMatchObject([{ enabled: false, configured: false }]);
  await button("Get secret").click();
  await expect(button("Hide secret")).toBeVisible();
  const secret = await dialog
    .locator("code")
    .filter({ hasText: /^whsec_/ })
    .innerText();
  await button("Hide secret").click();
  await button("Switch on").click();
  await expect(button("Pause")).toBeVisible();
  const live = (await list())[0]!;
  const runs = async () =>
    ((await app.call("workflows.runs", { workflow_id: live.id }, ws)) as WorkflowRunsPage).runs;
  const post = async (type: string, delivery: string) => {
    const response = await fetch(app.url + live.path, {
      method: "POST",
      headers: {
        "content-type": "application/json",
        authorization: "Bearer " + secret,
        "idempotency-key": delivery,
      },
      body: JSON.stringify({ type }),
    });
    return { status: response.status, ...(await response.json()) };
  };

  // The agent has to look up the current revision. Its first chat result
  // predates both setup and publication.
  const change = "Change that website routine to match paid orders only.";
  const only = [{ path: "type", equals: "order.paid" }];
  app.ai.turns.push({
    when: change,
    steps: [
      () => ({ tool: { name: "routines.webhooks", input: {} } }),
      ([out]) => {
        const row = outside<WebRoutine[]>(out, "routines.webhooks")?.[0];
        return row
          ? { tool: { name: "routines.webhook_draft", input: { ...row.draft, only } } }
          : { text: "Could not find the routine." };
      },
      () => ({ text: "Review the new filter." }),
    ],
  });
  await page.goto(app.url + "/chat/" + id);
  const box = page.getByRole("textbox", { name: /Message Chausar/ });
  await box.fill(change);
  await box.press("Enter");
  await expect(reviews).toHaveCount(2);
  const rows = await list();
  const draft = rows[0]!;
  expect(rows).toMatchObject([
    {
      id: live.id,
      path: live.path,
      enabled: true,
      configured: true,
      unpublished: true,
      version: live.version + 1,
      draft: { ...input, only },
    },
  ]);
  const stale = "Try changing it to cancelled orders using the earlier copy.";
  let refusal: unknown;
  app.ai.turns.push({
    when: stale,
    steps: [
      () => ({
        tool: {
          name: "routines.webhook_draft",
          input: { ...live.draft, only: [{ path: "type", equals: "order.cancelled" }] },
        },
      }),
      ([out]) => {
        refusal = out;
        return { text: "Checked the earlier copy." };
      },
    ],
  });
  await expect(page.getByText("Review the new filter.", { exact: true })).toBeVisible();
  await box.fill(stale);
  await box.press("Enter");
  await expect(page.getByText("Checked the earlier copy.", { exact: true })).toBeVisible();
  expect(JSON.stringify(refusal)).toMatch(/changed somewhere else/);
  await expect(reviews).toHaveCount(2);
  expect((await list())[0]!.draft).toEqual(draft.draft);
  await expect(app.call("workflows.publish", { id: live.id, hash: live.hash }, ws)).rejects.toThrow(
    /changed since/,
  );
  await reviews.first().click();
  await expect(dialog).toContainText("This routine has changed");
  const olderReview = page.url();
  await expect(button("Publish changes")).toHaveCount(0);
  await button("Review latest draft").click();
  await expect(dialog).toContainText('type = "order.paid"');
  await restart();
  await page.goto(app.url + "/chat/" + id);
  await expect(reviews).toHaveCount(2);
  await reviews.last().click();
  await expect(dialog).toContainText("The current version keeps running");
  await expect(dialog).toContainText('type = "order.paid"');
  await expect(button("Get secret")).toHaveCount(0);
  await page.screenshot({ path: info.outputPath("change.png"), animations: "disabled" });
  expect(await post("order.paid", "before")).toMatchObject({ filtered: true });

  // Even with a current ID and revision the event's agent cannot prepare its own edit.
  let unattended: unknown;
  app.ai.turns.push({
    when: input.prompt,
    steps: [
      () => ({ tool: { name: "routines.webhook_draft", input: { ...draft.draft, only: [] } } }),
      ([out]) => {
        unattended = out;
        return { text: "Finished the brief." };
      },
    ],
  });
  const prior = await post("lead", "enquiry");
  expect(prior.status).toBe(202);
  await expect.poll(runs).toMatchObject([{ id: prior.run_id, version: live.version, state: "done" }]);
  expect(JSON.stringify(unattended)).toContain("Only the owner can request this from a direct chat.");
  expect((await list())[0]!.draft).toEqual(draft.draft);
  app.ai.turns.pop();
  await button("Publish changes").click();
  await expect(dialog.getByText("Listening", { exact: true })).toBeVisible();
  expect(await post("lead", "after")).toMatchObject({ filtered: true });
  const paid = await post("order.paid", "order-1");
  expect(paid.status).toBe(202);
  expect(await post("order.paid", "order-1")).toMatchObject({ duplicate: true });
  await expect.poll(runs).toMatchObject([
    { id: paid.run_id, version: draft.version, state: "done" },
    { id: prior.run_id, version: live.version, state: "done" },
  ]);
  await restart();
  await page.addInitScript(() => localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi" })));
  await page.goto(olderReview);
  await expect(dialog).toContainText("इस नियमित काम में बदलाव हुआ है");
  await button("नया मसौदा देखें").click();
  await expect(dialog).toContainText('type = "order.paid"');
  expect((await page.content()).includes(secret)).toBe(false);
  expect(await post("lead", "later")).toMatchObject({ filtered: true });
  expect(await post("order.paid", "order-1")).toMatchObject({ duplicate: true });
  expect((await runs()).map((r) => r.id)).toEqual([paid.run_id, prior.run_id]);
  const another = await post("order.paid", "order-2");
  expect(another.status).toBe(202);
  await expect
    .poll(runs)
    .toMatchObject([
      { id: another.run_id, version: draft.version, state: "done" },
      { id: paid.run_id },
      { id: prior.run_id },
    ]);
  expect(await list()).toMatchObject([
    { id: live.id, path: live.path, version: draft.version, enabled: true, unpublished: false },
  ]);
  for (const read of [
    await list(),
    await runs(),
    await app.call("messages.list", { conversation_id: id }, ws),
    await app.call("activity.list", {}, ws),
    app.ai.seen,
  ]) {
    expect(JSON.stringify(read).includes(secret)).toBe(false);
  }
});

test("the workflow editor retains only the address and discards stale confirmations", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("New orders");
  const { id } = (await app.call(
    "workflows.save",
    {
      title: "Orders",
      definition: {
        nodes: [
          { id: "start", title: "Order received", kind: "trigger", config: { on: "webhook" } },
          { id: "done", kind: "end", config: {} },
        ],
        edges: [{ from: "start", to: "done" }],
      },
    },
    ws,
  )) as { id: string };
  const button = (name: string) => page.getByRole("button", { name, exact: true });
  const open = () => page.getByRole("group", { name: /^Order received/ }).click();
  await app.open(page, "/workflows/" + id, ws);
  await open();
  await button("Get secret").click();
  await expect(button("Hide secret")).toBeVisible();
  const shown = page.locator("code").filter({ hasText: /^whsec_/ });
  const original = await shown.innerText();
  await expect(button("Copy address")).toBeVisible();
  await page.reload();
  await open();
  await expect(button("Copy address")).toBeVisible();
  await expect(button("Get secret")).toHaveCount(0);
  expect((await page.content()).includes(original)).toBe(false);
  await button("Replace secret").click();
  await expect(button("Confirm replacement")).toBeVisible();
  await app.call("workflows.save", { id, title: "New orders" }, ws);
  await expect(button("Replace secret")).toBeVisible();
  await expect(button("Confirm replacement")).toHaveCount(0);
  await button("Replace secret").click();
  await button("Confirm replacement").click();
  await expect(button("Hide secret")).toBeVisible();
  const next = await shown.innerText();
  expect(next !== original).toBe(true);
  await page.reload();
  await open();
  await expect(button("Replace secret")).toBeVisible();
  await expect(shown).toHaveCount(0);
  const content = await page.content();
  expect(content.includes(original) || content.includes(next)).toBe(false);
});
