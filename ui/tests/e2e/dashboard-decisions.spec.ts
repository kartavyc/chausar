import type { Agent, Approval, Conversation, Dashboard } from "../../src/contracts";
import { expect, test, type Stage } from "./fixtures";

async function seed(app: Stage) {
  const ws = await app.workspace("Maple Avenue");
  const agent = ((await app.call("agents.list", {}, ws)) as Agent[]).find((a) => a.name === "Chausar")!;
  await app.call("agents.update", { id: agent.id, autonomy: "suggest" }, ws);
  await app.call("files.write", { path: "Expired listings.txt", text: "Local archive" }, ws);
  const d = (await app.call(
    "dashboards.save",
    {
      title: "Weekly sales",
      pages: [{ title: "Today", widgets: [{ kind: "stat", title: "All leads", query: { type: "lead" } }] }],
    },
    ws,
  )) as Dashboard;
  const chat = (await app.call("conversations.create", { title: "Monday reports" }, ws)) as Conversation;
  const when = "Prepare the reports";
  app.ai.turns.push({
    when,
    steps: [
      ...["Maple estimates", "Oak Terrace offers", "Pine Road viewings"].map((name) => () => ({
        tool: { name: "files.write", input: { path: name + ".txt", text: "Private evidence for " + name } },
      })),
      () => ({ tool: { name: "files.remove", input: { path: "Expired listings.txt" } } }),
      () => ({ text: "End of drafts." }),
    ],
  });
  const pending = async () => (await app.call("approvals.list", { state: "pending" }, ws)) as Approval[];
  await app.call("messages.send", { conversation_id: chat.id, text: when }, ws);
  await expect.poll(async () => (await pending()).length, { timeout: 20000 }).toBe(4);
  return { ws, d, requests: await pending() };
}

test("owners can filter and review one exact request while another window works", async ({
  page,
  app,
}, info) => {
  const { ws, requests } = await seed(app);
  const peer = await page.context().newPage();
  const answers: unknown[] = [];
  const held: (() => void)[] = [];
  const first = requests.find((a) => a.summary.includes("Pine Road"))!;
  await page.routeWebSocket("**/rpc", (socket) => {
    const server = socket.connectToServer();
    let delayed: number | undefined;
    socket.onMessage((raw) => {
      const req = JSON.parse(String(raw));
      if (req.op === "approvals.get" && req.input.id === first.id && !held.length) delayed = req.id;
      if (req.op === "approvals.answer") answers.push(req.input);
      server.send(raw);
    });
    server.onMessage((raw) => {
      if (delayed !== undefined && JSON.parse(String(raw)).id === delayed) {
        held.push(() => socket.send(raw));
        delayed = undefined;
      } else socket.send(raw);
    });
  });
  await app.open(page, "/dashboards", ws);
  await peer.goto(app.url + "/dashboards");
  const queue = page.getByRole("region", { name: "Pending decisions" });
  const total = queue.getByRole("button", { name: /Pending decisions/ });
  await expect(total).toHaveAccessibleName("Pending decisions 4");
  await total.press("Enter");
  await expect(queue.getByText(/Maple estimates/)).toHaveCount(0);
  await total.press("Space");
  // The preview shows only three rows, and several requests can expire together.
  await expect(queue.getByRole("listitem")).toHaveCount(3);
  await page.screenshot({ path: info.outputPath("queue.png"), animations: "disabled" });
  await queue.getByRole("button", { name: "Move to trash 1" }).click();
  await expect(queue).toContainText("Expired listings");
  await expect(queue).not.toContainText("Maple estimates");
  await queue.getByRole("button", { name: "All 4" }).click();
  await queue.getByRole("button", { name: "Show all 4 decisions" }).click();
  await expect(queue).toContainText("Expired listings");
  await queue.getByRole("button", { name: /Maple estimates/ }).press("Enter");
  const detail = page.getByRole("dialog", { name: "Review request" });
  await expect(detail).toContainText("Private evidence for Maple estimates");
  await expect(detail).not.toContainText("Oak Terrace");
  await expect(page).toHaveURL(app.url + "/dashboards");
  await page.screenshot({ path: info.outputPath("detail.png"), animations: "disabled" });
  await detail.getByRole("button", { name: "More", exact: true }).click();
  await page.getByRole("menuitem", { name: "Decline with a reason" }).click();
  const note = detail.getByRole("textbox", { name: "Reason for saying no" });
  await note.fill("Recheck the appraisal");
  const decline = async (name: RegExp) => {
    await peer.getByRole("region", { name: "Pending decisions" }).getByRole("button", { name }).click();
    const review = peer.getByRole("dialog", { name: "Review request" });
    await review.getByRole("button", { name: "No", exact: true }).click();
    await expect(review).toContainText("You said no");
    await review.getByRole("button", { name: "Close" }).click();
  };
  await peer.getByRole("button", { name: "Show all 4 decisions" }).click();
  await decline(/Oak Terrace/);
  await expect(page.getByText("Pending decisions", { exact: false }).first()).toContainText("3");
  await expect(note).toHaveValue("Recheck the appraisal");
  await decline(/Maple estimates/);
  await expect(detail).toContainText("You said no");
  await expect(note).toHaveCount(0);
  await expect(detail.getByRole("button", { name: /Say no|Yes, do it/ })).toHaveCount(0);
  await detail.getByRole("button", { name: "Close" }).click();
  await expect(total).toHaveAccessibleName("Pending decisions 2");
  await queue.getByRole("button", { name: /Pine Road/ }).click();
  await expect.poll(() => held.length).toBe(1);
  await expect(detail.getByRole("button", { name: /Yes, do it/ })).toHaveCount(0);
  await decline(/Pine Road/);
  await expect(detail).toContainText("You said no");
  held[0]!();
  await expect(detail).toContainText("You said no");
  await expect(detail.getByRole("button", { name: "Yes, do it" })).toHaveCount(0);
  await detail.getByRole("button", { name: "Close" }).click();
  await expect(total).toHaveAccessibleName("Pending decisions 1");
  await decline(/Expired listings/);
  await expect(queue).toHaveCount(0);
  expect(answers).toEqual([]);
  await peer.close();
});

test("pending decisions stay out of presentations, exports, copies and paired accounts", async ({
  page,
  app,
  browser,
}, info) => {
  const { ws, d, requests } = await seed(app);
  const path = "/dashboards/" + d.id;
  await app.open(page, path, ws);
  const button = page.getByRole("button", { name: "Pending decisions 4" });
  await expect(button).toBeVisible();
  await page.screenshot({ path: info.outputPath("board.png"), animations: "disabled" });
  await button.press("Enter");
  const tray = page.getByRole("dialog", { name: "Pending decisions" });
  await tray.getByRole("button", { name: "Show all 4 decisions" }).click();
  await expect(tray).toContainText("Maple estimates");
  await page.screenshot({ path: info.outputPath("tray.png"), animations: "disabled" });
  await tray.getByRole("button", { name: /Maple estimates/ }).click();
  const detail = page.getByRole("dialog", { name: "Review request" });
  await expect(detail).toContainText("Private evidence for Maple estimates");
  await detail.getByRole("button", { name: "Close" }).click();
  await tray.getByRole("button", { name: "Close" }).click();
  const privateText = /Maple estimates|Pending decisions|Private evidence|Expired listings/i;
  await page.getByRole("button", { name: "Full screen" }).click();
  const presentation = page.getByRole("dialog", { name: "Dashboard presentation" });
  await expect(presentation).toContainText("All leads");
  await expect(page.locator("body")).not.toContainText(privateText);
  await presentation.getByRole("button", { name: "End presentation" }).click();
  await expect(button).toBeVisible();
  await page.getByRole("button", { name: "Share live dashboard" }).click();
  const live = await page.getByRole("textbox", { name: "Live dashboard link" }).inputValue();
  const ref = { id: d.id };
  const preview = await app.call("dashboards.publish_preview", ref, ws);
  const download = await app.call("dashboards.export", ref, ws);
  const snapshot = await app.call("dashboards.snapshot", ref, ws);
  const history = await app.call("dashboards.snapshots", { ...ref, figures: [] }, ws);
  const copy = await app.call("dashboards.save", { title: "Weekly copy", pages: d.pages }, ws);
  expect(copy).toMatchObject({ pages: d.pages });
  const template = await app.call("market.export", { kind: "dashboard", item: d.id }, ws);
  for (const output of [live, preview, download, snapshot, history, copy, template]) {
    const value = JSON.stringify(output);
    expect(value).not.toMatch(privateText);
    for (const a of requests) expect(value).not.toContain(a.id);
  }
  await page.goto(live);
  await expect(presentation).toContainText("All leads");
  await expect(page.locator("body")).not.toContainText(privateText);
  for (const role of ["member", "viewer"]) {
    const name = "Maple " + role;
    const { code } = (await app.call("devices.pair_start", { name, role, workspaces: [ws] })) as {
      code: string;
    };
    const response = await fetch(app.url + "/api/pair", {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ code, name }),
    });
    const { ok } = (await response.json()) as { ok: { token: string } };
    const paired = await browser.newPage();
    try {
      await paired.addInitScript(
        ([host, id]) => localStorage.setItem("chausar.workspace", JSON.stringify({ [host]: id })),
        [new URL(app.url).host, ws] as const,
      );
      await paired.goto(app.url + "/#token=" + ok.token);
      for (const url of [app.url + "/dashboards", app.url + path, live]) {
        await paired.goto(url);
        await expect(paired.getByText("All leads", { exact: true }).first()).toBeVisible();
        await expect(paired.locator("body")).not.toContainText(privateText);
      }
    } finally {
      await paired.close();
    }
  }
});

test("owners can review in narrow Hindi and expired requests leave the queue", async ({
  page,
  app,
}, info) => {
  const { ws, d } = await seed(app);
  await page.setViewportSize({ width: 390, height: 844 });
  await page.addInitScript(() =>
    localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi", theme: "dark" })),
  );
  await app.open(page, "/dashboards", ws);
  const queue = page.getByRole("region", { name: "बाकी फ़ैसले" });
  await queue.getByRole("button", { name: "सभी 4 फ़ैसले दिखाएँ" }).click();
  await expect(queue).toContainText("Maple estimates");
  await expect(queue).toContainText("फ़ाइल में बदलाव");
  await page.screenshot({ path: info.outputPath("hindi.png"), animations: "disabled" });
  expect(await queue.evaluate((el) => el.scrollWidth - el.clientWidth)).toBeLessThanOrEqual(1);
  await queue.getByRole("button", { name: /Maple estimates/ }).click();
  const detail = page.getByRole("dialog", { name: "अनुरोध जाँचें" });
  await expect(detail).toContainText("Private evidence for Maple estimates");
  await page.screenshot({ path: info.outputPath("hindi-review.png"), animations: "disabled" });
  await detail.getByRole("button", { name: "बंद करें" }).click();
  await page.goto(app.url + "/dashboards/" + d.id);
  const button = page.getByRole("button", { name: /बाकी फ़ैसले/ });
  await expect(button).toBeVisible();
  await page.screenshot({ path: info.outputPath("hindi-board.png"), animations: "disabled" });
  await button.click();
  const tray = page.getByRole("dialog", { name: "बाकी फ़ैसले" });
  await tray.getByRole("button", { name: "सभी 4 फ़ैसले दिखाएँ" }).click();
  await expect(tray).toContainText("Maple estimates");
  await page.screenshot({ path: info.outputPath("hindi-tray.png"), animations: "disabled" });
  await page.clock.setFixedTime(new Date(Date.now() + 8 * 24 * 3600000));
  await expect(tray).toContainText("कोई फ़ैसला बाकी नहीं है।");
  await tray.getByRole("button", { name: "बंद करें" }).click();
  await expect(button).toHaveCount(0);
});

test("a delayed approval list stays in its own workspace", async ({ page, app }) => {
  const { ws, requests } = await seed(app);
  const otherName = "Quiet office " + ws.slice(-5);
  const other = await app.workspace(otherName);
  await app.call("dashboards.from_template", { template: "sales" }, other);
  let delay = false;
  const held: (() => void)[] = [];
  await page.routeWebSocket("**/rpc", (socket) => {
    const server = socket.connectToServer();
    const waiting = new Set<number>();
    socket.onMessage((raw) => {
      const req = JSON.parse(String(raw));
      if (delay && req.op === "approvals.list" && req.workspace === ws) waiting.add(req.id);
      server.send(raw);
    });
    server.onMessage((raw) => {
      const frame = JSON.parse(String(raw));
      if (waiting.delete(frame.id)) held.push(() => socket.send(raw));
      else socket.send(raw);
    });
  });
  await app.open(page, "/dashboards", ws);
  await expect(page.getByRole("button", { name: "Pending decisions 4" })).toBeVisible();
  delay = true;
  await app.call("approvals.answer", { id: requests[0]!.id, approve: false }, ws);
  await expect.poll(() => held.length).toBeGreaterThan(0);
  await page.getByRole("button", { name: /Workspace: .*Maple Avenue/ }).click();
  await page.getByRole("menuitemcheckbox", { name: otherName }).click();
  await expect(page.getByRole("button", { name: "Workspace: " + otherName })).toBeVisible();
  await page.getByRole("link", { name: "Dashboards", exact: true }).click();
  await expect(page.getByRole("region", { name: "Saved dashboards" })).toContainText("Sales");
  for (const release of held) release();
  await expect(page.getByRole("button", { name: "New dashboard" })).toBeVisible();
  await expect(page.locator("body")).not.toContainText(/Pending decisions|Maple estimates|Oak Terrace/);
});
