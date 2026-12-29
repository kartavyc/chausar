import { readFile } from "node:fs/promises";
import type { Locator } from "@playwright/test";
import type { Conversation, Dashboard, Message, Widget } from "../../src/contracts";
import { expect, test, type Stage } from "./fixtures";

// A single assistant reply. Each card must resolve its own block, even after a reload.
function review(hi: boolean) {
  const examples = [
    ["line", "Daily margin", "रोज़ की बचत", "Day,East,West\nMon,-5,7\nTue,0,3.5\nWed,12,9"],
    ["area", "Weekly orders", "साप्ताहिक ऑर्डर", "Week,Web,Shop\nW1,8,3\nW2,6,5\nW3,9,7", "stacked: true"],
    ["bar", "Repairs", "मरम्मत", "Item,Jobs\nFan,12\nPump,8\nIron,4", "horizontal: true"],
    ["pie", "Order mix", "ऑर्डर के स्रोत", "Source,Orders\nPhone,12\nWeb,5\nShop,3"],
    ["funnel", "Booking stages", "बुकिंग के चरण", "Stage,Count\nCalls,40\nVisits,30\nBooked,10"],
    ["gauge", "Daily goal", "आज का लक्ष्य", hi ? "पूरे,लक्ष्य\n27,25" : "Done,Goal\n27,25"],
    ["heatmap", "Store visits", "दुकान पर आए लोग", "Day,Visits\nMon,12\nTue,0\nWed,45\nThu,30"],
    ["radar", "Service ratings", "सेवा की रेटिंग", "Area,Now,Past\nSpeed,9,6\nCost,7,8\nCare,8,5\nHelp,6,4"],
    [
      "gantt",
      "Shop refit",
      "दुकान की सजावट",
      "Job,Start,End\nPaint,2026-12-01,2026-12-02\nLights,2026-12-03,2026-12-03",
    ],
    [
      "candlestick",
      "Tea prices",
      "चाय के भाव",
      "Date,Open,High,Low,Close\n2026-12-02,84,88,79,80\n2026-12-01,78,85,75,84",
    ],
    [
      "sankey",
      "Order flow",
      "ऑर्डर का सफ़र",
      "From,To,Qty\nWeb,Pack,12\nShop,Pack,8\nPack,Sent,17\nPack,Held,3",
    ],
    [
      "scatter",
      "Calls and sales",
      "कॉल और बिक्री",
      hi
        ? "कॉल,बिक्री,क्षेत्र\n2,1,उत्तर\n5,3,पूर्व\n8,7,दक्षिण"
        : "Calls,Sales,Zone\n2,1,North\n5,3,East\n8,7,South",
    ],
  ] as const;
  const lines: string[] = [];
  const charts = examples.map(([kind, en, hindi, csv, option]) => {
    const title = hi ? hindi : en;
    const line = lines.length + 1;
    lines.push("~~~" + kind, "title: " + title, ...(option ? [option] : []), ...csv.split("\n"), "~~~", "");
    return { kind, title, line, cells: csv.split("\n").map((row) => row.split(",")) };
  });
  return { charts, text: lines.join("\n") };
}
type Example = ReturnType<typeof review>["charts"][number];

async function prepare(app: Stage, hi: boolean) {
  const { charts, text } = review(hi);
  const title = hi ? "दिसंबर की रिपोर्ट" : "December review";
  const ws = await app.workspace(title);
  const chat = (await app.call("conversations.create", { title }, ws)) as Conversation;
  const prompt = hi ? "दुकान के चार्ट दिखाएँ" : "Show the shop charts";
  app.ai.turns.push({ when: prompt, steps: [() => ({ text })] });
  const conversation_id = chat.id;
  await app.call("messages.send", { conversation_id, text: prompt }, ws);
  const reply = async () =>
    ((await app.call("messages.list", { conversation_id }, ws)) as Message[]).find(
      (m) => m.sender.kind === "agent" && m.state === "complete",
    );
  await expect.poll(reply).toBeTruthy();
  const message = (await reply())!;
  const part = message.parts.findIndex((p) => p.type === "text");
  const refs = [];
  const widgets: Widget[] = [];
  for (const { kind, line, title } of charts) {
    const input = { message_id: message.id, part, path: [line] };
    const { fingerprint } = (await app.call("dashboards.chat_data", input, ws)) as { fingerprint: string };
    const query = { op: "dashboards.chat_data", input: { ...input, fingerprint } };
    refs.push(query);
    // Pin the final block through the owner controls, beside the other eleven.
    if (kind === "scatter") continue;
    widgets.push({
      id: kind,
      title,
      query,
      kind: kind === "line" || kind === "pie" ? kind : "table",
      layout: { x: (widgets.length % 2) * 6, y: Math.floor(widgets.length / 2) * 6, w: 6, h: 6 },
    });
  }
  const board = (await app.call("dashboards.save", { title, pages: [{ title, widgets }] }, ws)) as Dashboard;
  return { charts, board, refs, ws, path: "/chat/" + chat.id, messageId: message.id };
}

// A click alone can silently pan an overflowing container. Check horizontal fit before
// scrolling vertically, including clipping inside a card even when the page itself fits.
async function reachable(item: Locator, scrollable = false) {
  await expect(item).toBeVisible();
  await expect
    .poll(
      () =>
        item.evaluate((el, scrollable) => {
          const box = el.getBoundingClientRect();
          let left = 0,
            right = window.innerWidth;
          for (let p = el.parentElement; p; p = p.parentElement) {
            if (getComputedStyle(p).overflowX === "visible") continue;
            const edge = p.getBoundingClientRect().left + p.clientLeft;
            left = Math.max(left, edge);
            right = Math.min(right, edge + p.clientWidth);
          }
          return Math.ceil(
            Math.max(left - box.left, box.right - right, scrollable ? 0 : el.scrollWidth - el.clientWidth),
          );
        }, scrollable),
      { message: "Horizontal clipping of " + item },
    )
    .toBeLessThanOrEqual(1);
  await item.evaluate((el) => el.scrollIntoView({ block: "center", inline: "nearest" }));
  await expect(item).toBeInViewport({ ratio: 0.99 });
}

async function activate(item: Locator, phone: boolean) {
  await reachable(item);
  if (phone) await item.tap();
  else await item.click();
}

async function plot(card: Locator, chart: Example, hi: boolean, phone: boolean, chat: boolean) {
  const { kind, cells, title } = chart;
  const figure = card.getByRole("figure", { name: title, exact: true });
  if (kind === "line" || kind === "area") {
    await reachable(figure);
    await expect(figure.locator('svg path[fill="none"]')).toHaveCount(2);
    await expect(figure.locator('svg path:not([fill="none"])')).toHaveCount(kind === "area" ? 2 : 0);
    const group = figure.getByRole("group");
    await group.press("ArrowRight");
    const row = cells[1]!;
    await expect(group.locator('[aria-live="polite"]')).toHaveText(
      row[0] +
        ": " +
        cells[0]!
          .slice(1)
          .map((name, i) => name + " " + row[i + 1])
          .join(", "),
    );
    await group.blur();
  } else if (kind === "pie" || kind === "funnel" || kind === "bar") {
    await reachable(figure);
    const marks = figure.locator('span[style*="width"]');
    await expect(marks).toHaveCount(3);
    const widths = await marks.evaluateAll((items) => items.map((el) => el.getBoundingClientRect().width));
    const expected = kind === "pie" ? [12, 5, 3] : kind === "bar" ? [12, 8, 4] : [40, 30, 10];
    expect(widths[0]).toBeGreaterThan(50);
    for (const [i, width] of widths.entries())
      expect(width / widths[0]!).toBeCloseTo(expected[i]! / expected[0]!, 2);
    if (kind !== "bar")
      await expect(figure.getByText(kind === "pie" ? "60%" : "25%", { exact: true })).toBeVisible();
  } else if (kind === "gauge") {
    await expect(card.locator("svg text")).toHaveText("108.0%");
    await reachable(card.getByText(hi ? "पूरे 27 · लक्ष्य 25" : "Done 27 · Goal 25"));
  } else if (kind === "heatmap") {
    await reachable(card.getByText("0 – 45"));
    const tiles = card.locator("div[style*='opacity']");
    await expect(tiles).toHaveCount(4);
    const shades = await tiles.evaluateAll((items) =>
      items.map((el) => Number(getComputedStyle(el).opacity)),
    );
    expect(shades[2]).toBeGreaterThan(shades[3]!);
    expect(shades[3]).toBeGreaterThan(shades[0]!);
    expect(shades[0]).toBeGreaterThan(shades[1]!);
  } else if (kind === "radar") {
    const radar = card.getByRole("img", { name: title });
    await reachable(radar);
    await expect(radar.locator("polygon title")).toHaveText(["Now · 9, 7, 8, 6", "Past · 6, 8, 5, 4"]);
  } else if (kind === "scatter") {
    const points = card.getByRole("img", { name: hi ? /बिंदु वाला चार्ट/ : /Scatter plot/ });
    await reachable(points);
    await expect(points.locator("circle")).toHaveCount(3);
    if (phone) await points.locator("circle").nth(1).tap();
    else await points.press("ArrowRight");
    await expect(card.locator('p[aria-live="polite"]')).toHaveText(
      hi ? "कॉल 5 · बिक्री 3 · क्षेत्र पूर्व" : "Calls 5 · Sales 3 · Zone East",
    );
  } else {
    const label = {
      gantt: hi ? "काम की समयरेखा" : "Task timeline",
      candlestick: hi ? "हर दिन का भाव" : "Daily prices",
      sankey: hi ? "प्रवाह की मात्रा" : "Flow amounts",
    }[kind];
    const frame = card.getByRole("region", { name: label, exact: true });
    const image = frame.getByRole("img", { name: label, exact: true });
    await reachable(frame, true);
    await expect(image.locator("rect")).toHaveCount(kind === "sankey" ? 5 : 2);
    if (kind === "sankey")
      await expect(image.locator("path title")).toHaveText([
        "Web → Pack · 12",
        "Pack → Sent · 17",
        "Pack → Held · 3",
        "Shop → Pack · 8",
      ]);
    if (kind === "candlestick")
      await expect(image.locator("g title")).toHaveText([/2026-12-01.*84$/, /2026-12-02.*80$/]);
    if (kind === "gantt")
      await expect(image.locator("g title")).toHaveText(cells.slice(1).map((r) => r.join(" · ")));
    const text = hi ? "और देखने के लिए दाईं ओर स्क्रॉल करें" : "Scroll right to see more";
    const hint = card.getByText(text, { exact: true });
    const overflow = await frame.evaluate((el) => el.scrollWidth - el.clientWidth);
    // The same chart fits a wide reply but may overflow a half-width dashboard card.
    if (!phone && chat && kind === "gantt") expect(overflow).toBe(0);
    if (overflow > 0) {
      await expect(frame).toHaveAccessibleDescription(text);
      await reachable(hint);
      if (phone && kind === "gantt") {
        await card
          .page()
          .screenshot({ path: test.info().outputPath(chat ? "chat-hint.png" : "dashboard-hint.png") });
      }
    } else {
      await expect(hint).toHaveCount(0);
      await expect(frame).toHaveAccessibleDescription("");
    }
    // Only the labelled frame should pan on phones. Both ends must be reachable.
    if (phone) {
      expect(
        await frame.evaluate(
          (el) => el.scrollWidth > el.clientWidth && getComputedStyle(el).overflowX === "auto",
        ),
      ).toBe(true);
      expect(await frame.evaluate((el) => el.scrollLeft)).toBe(0);
      await image.locator("rect").first().scrollIntoViewIfNeeded();
      await expect(image.locator("rect").first()).toBeInViewport({ ratio: 0.99 });
      const end = image.locator("rect").last();
      await end.scrollIntoViewIfNeeded();
      await expect(end).toBeInViewport({ ratio: 0.99 });
      expect(await frame.evaluate((el) => el.scrollLeft)).toBeGreaterThan(0);
    }
    if (overflow > 0) {
      const height = await card.evaluate((el) => el.clientHeight);
      await frame.evaluate((el) => el.scrollTo(el.scrollWidth, 0));
      await expect(hint).toBeHidden();
      await expect(frame).toHaveAccessibleDescription("");
      expect(await frame.evaluate((el) => el.scrollLeft)).toBeCloseTo(overflow, 0);
      expect(await card.evaluate((el) => el.clientHeight)).toBe(height);
      await frame.evaluate((el) => el.scrollTo(0, 0));
      await expect(hint).toBeVisible();
      await expect(frame).toHaveAccessibleDescription(text);
    }
  }
}

async function inspect(card: Locator, chart: Example, hi: boolean, phone: boolean, chat: boolean) {
  const { title, cells, kind } = chart;
  await reachable(card.getByRole("heading", { name: title, exact: true }));
  const action = chat
    ? card.getByRole("button", { name: hi ? "डैशबोर्ड पर पिन करें" : "Pin to dashboard" })
    : card.getByRole("button", { name: hi ? title + " के बारे में" : "About " + title });
  await reachable(action);
  await plot(card, chart, hi, phone, chat);
  // A responsive outer box can fit even when a tick or a label is lost inside the SVG.
  const clippedLabels = await card.locator("svg text").evaluateAll((labels) =>
    labels
      .filter((label) => {
        const svg = label.closest("svg")!.getBoundingClientRect();
        const box = label.getBoundingClientRect();
        return (
          !box.width ||
          !box.height ||
          box.left < svg.left - 1 ||
          box.right > svg.right + 1 ||
          box.top < svg.top - 1 ||
          box.bottom > svg.bottom + 1
        );
      })
      .map((label) => label.textContent),
  );
  expect(clippedLabels, "Clipped chart labels").toEqual([]);
  const radio = chat && (kind === "pie" || kind === "line");
  const data = radio
    ? card.getByRole("radio", { name: hi ? "आँकड़े" : "Data", exact: true })
    : card.getByRole("button", { name: hi ? "आँकड़े देखें" : "View data", exact: true });
  await activate(data, phone);
  const table = card.getByRole("table", { name: title, exact: true });
  await expect(table).toBeVisible();
  await expect(table.getByRole("columnheader").getByRole("button")).toHaveText(cells[0]!);
  await expect(table.getByRole("row")).toHaveCount(cells.length);
  const values = table.getByRole("cell").locator("span[title]");
  await expect(values).toHaveText(cells.slice(1).flat());
  const clipped = await table.locator("td span[title], th button").evaluateAll((nodes) =>
    nodes
      .filter((node) => {
        const cell = node.closest("td, th")!;
        const rect = node.getBoundingClientRect(),
          bounds = cell.getBoundingClientRect();
        return (
          !rect.width ||
          rect.left < bounds.left - 1 ||
          rect.right > bounds.right + 1 ||
          cell.scrollWidth > cell.clientWidth + 1
        );
      })
      .map((node) => node.textContent),
  );
  expect(clipped, "Clipped table values").toEqual([]);
  const last = values.last();
  await last.evaluate((el) => el.scrollIntoView({ block: "center", inline: "center" }));
  await expect(last).toBeInViewport({ ratio: 0.99 });
  const download = card.getByRole("button", { name: hi ? /^(CSV|सीएसवी) डाउनलोड करें$/ : "Download CSV" });
  await reachable(download);
  if (kind === "scatter") {
    const filter = card.getByRole("searchbox", { name: hi ? "पंक्तियाँ छाँटें" : "Filter rows" });
    await reachable(filter);
    await filter.fill(cells[2]![2]!);
    await expect(values).toHaveText(cells[2]!);
    const file = card.page().waitForEvent("download");
    await activate(download, phone);
    const csv = await readFile(await (await file).path(), "utf8");
    expect(csv.trim().split(/\r?\n/)).toEqual([
      cells[0]!.map((h) => '"' + h + '"').join(","),
      hi ? '5,3,"पूर्व"' : '5,3,"East"',
    ]);
  }
  const back = radio
    ? card.getByRole("radio", { name: hi ? "चार्ट" : "Chart", exact: true })
    : card.getByRole("button", { name: hi ? "चार्ट पर वापस जाएँ" : "Back to chart" });
  await activate(back, phone);
  await expect(data).toBeVisible();
  await expect(card.locator("table[aria-rowcount]")).toHaveCount(0);
}

for (const phone of [true, false]) {
  test.describe(phone ? "phone web" : "desktop web", () => {
    const viewport = phone ? { width: 390, height: 844 } : { width: 1366, height: 900 };
    test.use({ viewport, hasTouch: phone, isMobile: phone });
    for (const hi of [true, false]) {
      test(
        "inspect all twelve reply charts and reopen their dashboard in " + (hi ? "Hindi" : "English"),
        async ({ app, page }, info) => {
          test.setTimeout(90000);
          const { charts, board, refs, ws, path, messageId } = await prepare(app, hi);
          if (hi)
            await page.addInitScript(() =>
              localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi" })),
            );
          const errors: string[] = [];
          page.on("pageerror", (e) => errors.push(e.message));
          await app.open(page, path, ws);
          const log = page.getByRole("log");
          const pin = hi ? "डैशबोर्ड पर पिन करें" : "Pin to dashboard";
          const buttons = log.getByRole("button", { name: pin });
          await expect(buttons).toHaveCount(12);
          for (const chart of charts) {
            const card = log.getByRole("heading", { name: chart.title, exact: true }).locator("../..");
            await test.step("Chat " + chart.kind, () => inspect(card, chart, hi, phone, true));
          }
          expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(
            viewport.width,
          );
          await page.screenshot({ path: info.outputPath("reply.png") });
          await activate(buttons.last(), phone);
          const dialog = page.getByRole("dialog", { name: pin });
          await expect(
            dialog.getByRole("img", { name: hi ? /बिंदु वाला चार्ट/ : /Scatter plot/ }).locator("circle"),
          ).toHaveCount(3);
          await activate(dialog.getByRole("combobox", { name: hi ? "कहाँ पिन करें" : "Destination" }), phone);
          await activate(page.getByRole("option", { name: board.title }), phone);
          await activate(dialog.getByRole("button", { name: hi ? "पिन करके खोलें" : "Pin and open" }), phone);
          await expect(page).toHaveURL(new RegExp("/dashboards/" + board.id));
          const read = async () => (await app.call("dashboards.get", { id: board.id }, ws)) as Dashboard;
          const saved = await read();
          expect(saved.version).toBe(board.version + 1);
          expect(saved.pages[0]!.widgets!.map((w) => w.query)).toEqual(refs);
          await page.reload();
          const source = hi ? "मूल जवाब" : "Original reply";
          const original = page.getByRole("link", { name: source, exact: true });
          await expect(original).toHaveCount(12);
          for (const chart of charts) {
            const card = page.getByRole("region", { name: chart.title, exact: true });
            await test.step("Dashboard " + chart.kind, async () => {
              const link = card.getByRole("link", { name: source });
              await expect(link).toHaveAttribute("href", path + "?message=" + messageId);
              await reachable(link);
              await inspect(card, chart, hi, phone, false);
            });
          }
          await page.screenshot({ path: info.outputPath("dashboard.png") });
          expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(
            viewport.width,
          );
          await activate(original.last(), phone);
          await expect(page).toHaveURL(app.url + path + "?message=" + messageId);
          await expect(buttons).toHaveCount(12);
          expect(await read()).toEqual(saved);
          expect(errors).toEqual([]);
        },
      );
    }
  });
}
