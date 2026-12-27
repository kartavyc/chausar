import { expect, test } from "./fixtures";
import type {
  Conversation,
  Dashboard,
  Message,
  Published,
  PublishPreview,
  Widget,
} from "../../src/contracts";

const examples = [
  ["area", "Weekly calls", "stacked: true\nWeek,Direct,Referral\nW1,7,4\nW2,10,8\nW3,8,6\nW4,14,12"],
  ["gauge", "Goal reached", "Booked,Target\n27,25"],
  ["line", "Growth", "Week,New,Returning\nW1,-4,3.20\nW2,3,7\nW3,-2,9\nW4,12,8"],
  ["pie", "Where customers found us", "Channel,Count\nReferrals,14\nSearch,28\nEvents,10"],
  ["bar", "Follow up", "horizontal: true\nStage,Change\nEnquiries,12\nWaiting,-4\nBooked,8"],
  [
    "sankey",
    "From enquiry to appointment",
    "Source,Next,Count\nWeb,Review,16\nPhone,Review,8\nReview,Booked,21\nReview,Waiting,3",
  ],
  ["radar", "Review scores", "Area,Current,Baseline\nService,9,6\nDelivery,7,5\nSupport,8,7\nPrice,7,6"],
  ["scatter", "Activity", "Calls,Replies,Area\n1,1,North\n3,2,East\n7,4,South\n9,7,West"],
  ["gantt", "Schedule", "Task,Start,End\nIntake,2026-12-01,2026-12-02\nReview,2026-12-03,2026-12-03"],
  ["candlestick", "Daily price", "Date,Open,High,Low,Close\n2026-12-02,8,10,5,6\n2026-12-01,6,11,4,8"],
  ["heatmap", "Team activity", "Day,Calls\nMonday,42\nTuesday,12\nWednesday,35\nThursday,9\nFriday,60"],
  ["funnel", "Sales stages", "Stage,Count\nLeads,25\nContacted,20\nBooked,7"],
] as const;

test("all twelve chat chart types travel with an offline report and the exact protected preview", async ({
  app,
  page,
  browser,
}, info) => {
  const ws = await app.workspace("December review");
  const chat = (await app.call("conversations.create", { title: "Internal prep" }, ws)) as Conversation;
  const prompt = "Prepare the December client charts";
  const lines = ["Keep the internal notes private.", ""];
  const refs = examples.map(([type, title, csv]) => {
    const line = lines.length + 1;
    lines.push("~~~" + type, "title: " + title, ...csv.split("\n"), "~~~", "");
    return { line, title, type };
  });
  app.ai.turns.push({ when: prompt, steps: [() => ({ text: lines.join("\n") })] });
  await app.call("messages.send", { conversation_id: chat.id, text: prompt }, ws);
  const reply = async () =>
    ((await app.call("messages.list", { conversation_id: chat.id }, ws)) as Message[]).find(
      (m) => m.sender.kind === "agent" && m.state === "complete",
    );
  await expect.poll(reply).toBeTruthy();
  const m = (await reply())!;
  const part = m.parts.findIndex((p) => p.type === "text");
  const widgets: Widget[] = [];
  for (const { type, line, title } of refs) {
    const input = { message_id: m.id, part, path: [line] };
    const { fingerprint } = (await app.call("dashboards.chat_data", input, ws)) as { fingerprint: string };
    const kind = type === "line" || type === "pie" ? type : "table";
    widgets.push({
      id: type,
      kind,
      title,
      query: { op: "dashboards.chat_data", input: { ...input, fingerprint } },
      layout: { x: (widgets.length % 2) * 6, y: Math.floor(widgets.length / 2) * 6, w: 6, h: 6 },
    });
  }
  const board = (await app.call(
    "dashboards.save",
    { title: "December · Client report", pages: [{ title: "Results", widgets }] },
    ws,
  )) as Dashboard;
  const { id } = board;
  const { html } = (await app.call("dashboards.export", { id }, ws)) as { html: string };
  const requests: string[] = [];
  await page.route("**/*", (r) => {
    requests.push(r.request().url());
    return r.abort();
  });
  expect(html).not.toMatch(/<script|id="reader-state"/);
  await page.setContent(html);
  await expect(page.locator("figure.plot")).toHaveCount(12);
  await expect(page.getByRole("table")).toHaveCount(12);
  await expect(page.getByText("108.0%", { exact: true })).toBeVisible();
  await expect(page.getByRole("cell", { name: "3.20", exact: true })).toBeVisible();
  await expect(page.locator("script,link,iframe,img,object,a")).toHaveCount(0);
  for (const { type } of refs) await expect(page.locator("figure." + type)).toBeVisible();
  for (const width of [1320, 390]) {
    await page.setViewportSize({ width, height: 900 });
    await page.emulateMedia({ colorScheme: width === 390 ? "dark" : "light" });
    expect(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth)).toBeTruthy();
    await page.screenshot({ path: info.outputPath("figures-" + width + ".png") });
  }
  await page.emulateMedia({ media: "print" });
  expect(await page.locator("figure").evaluateAll((figs) => figs.every((f) => f.clientHeight > 0))).toBe(
    true,
  );
  expect(requests).toEqual([]);
  const protection = "week";
  const preview = (await app.call("dashboards.publish_preview", { id, protection }, ws)) as PublishPreview;
  expect(preview.html).not.toMatch(/Internal prep|internal notes private|NaN|Infinity/);
  expect(preview.html).not.toContain(m.id);
  const link = (await app.call(
    "dashboards.publish",
    { id, protection, content: preview.content },
    ws,
  )) as Published;
  const url = app.url + link.path;
  const client = await browser.newPage({ javaScriptEnabled: false });
  try {
    await client.goto(url);
    await expect(client.locator("figure,table")).toHaveCount(0);
    expect(await client.content()).not.toContain("December");
    await client.getByLabel("Passcode").fill(link.passcode!);
    const opened = client.waitForResponse((r) => r.url() === url && r.request().method() === "POST");
    await client.getByRole("button").click();
    // The publishing time can cross a minute boundary after preview.
    const untimed = (html: string) => html.replace(/ · as of [^<]*<\/small>/, "</small>");
    // Unlocking mints the reader proof. Everything else, including the controls
    // and their fixed script, must match what the publisher reviewed.
    const served = await (await opened).text();
    const proof = /id="reader-state" data-proof="[a-f0-9]{64}"/;
    expect(served).toMatch(proof);
    expect(preview.html).toContain('id="reader-state" data-proof=""');
    expect(untimed(served.replace(proof, 'id="reader-state" data-proof=""'))).toBe(untimed(preview.html));
    await expect(client.locator("figure.plot")).toHaveCount(12);
    await app.call("dashboards.unpublish", { id }, ws);
    expect((await client.request.post(url, { form: { passcode: link.passcode! } })).status()).toBe(404);
  } finally {
    await client.close();
  }
});
