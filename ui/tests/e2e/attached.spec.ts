import { DatabaseSync } from "node:sqlite";
import { deflateSync } from "node:zlib";
import { expect, test, sendFromHome } from "./fixtures";
import { recording } from "./recording";

/** What an agent's `show` adds to its message: a card naming a thing. */
function attach(home: string, conversation: string, cards: { kind: string; id: string }[]) {
  const db = new DatabaseSync(`${home}/chausar.sqlite`);
  db.exec("PRAGMA busy_timeout = 4000");
  const m = db
    .prepare("SELECT id FROM messages WHERE conversation_id=? AND sender='agent' ORDER BY seq DESC LIMIT 1")
    .get(conversation) as { id: string };
  const { n } = db
    .prepare("SELECT COALESCE(MAX(idx), -1) + 1 AS n FROM message_parts WHERE message_id=?")
    .get(m.id) as {
    n: number;
  };
  cards.forEach((c, i) =>
    db
      .prepare("INSERT INTO message_parts(message_id, idx, item, body) VALUES (?, ?, NULL, ?)")
      .run(m.id, n + i, JSON.stringify({ type: "card", ...c })),
  );
  db.close();
}

for (const [language, width] of [
  ["en", 1440],
  ["hi", 390],
] as const)
  test(`what an agent shows in a message is drawn small, and a gone one says so (${language}, ${width})`, async ({
    page,
    app,
  }) => {
    const ws = await app.workspace(`Neel Nursery ${language}`);
    const node = (id: string, kind: string, title: string, config: object) => ({ id, kind, title, config });
    const w = (await app.call(
      "workflows.save",
      {
        title: "Water the plants",
        definition: {
          nodes: [
            node("start", "trigger", "", { on: "manual" }),
            node("ask", "human", "Ask which beds", { question: "Which beds?" }),
            node("done", "end", "", { result: "ok" }),
          ],
          edges: [
            { from: "start", to: "ask" },
            { from: "ask", to: "done" },
          ],
        },
      },
      ws,
    )) as { id: string };
    const task = (await app.call("tasks.create", { title: "Count the saplings" }, ws)) as { id: string };
    const c = (await app.call(
      "objects.create",
      { type: "customer", fields: { name: "Ira Sen", phone: "+91 98000 00222", city: "Pune" } },
      ws,
    )) as { id: string };
    const d = (await app.call(
      "dashboards.save",
      {
        title: "Nursery today",
        pages: [
          {
            title: "Main",
            widgets: [
              {
                kind: "stat",
                title: "Customers",
                query: { type: "customer", measures: [{ fn: "count", as: "n" }] },
              },
            ],
          },
        ],
      },
      ws,
    )) as { id: string };
    await app.open(page, "/", ws);
    await sendFromHome(page, "Hello");
    await page.waitForURL(/\/chat\//);
    const conversation = new URL(page.url()).pathname.split("/").pop() ?? "";
    await expect
      .poll(() => {
        const db = new DatabaseSync(`${app.home}/chausar.sqlite`, { readOnly: true });
        const r = db
          .prepare(
            "SELECT count(*) AS n FROM messages WHERE conversation_id=? AND sender='agent' AND state='complete'",
          )
          .get(conversation) as { n: number };
        db.close();
        return r.n;
      })
      .toBeGreaterThan(0);
    attach(app.home, conversation, [
      { kind: "workflow", id: w.id },
      { kind: "task", id: task.id },
      { kind: "object", id: c.id },
      { kind: "dashboard", id: d.id },
      { kind: "workflow", id: "wf_gone" },
    ]);
    if (language === "hi")
      await page.evaluate(() => {
        const prefs = JSON.parse(localStorage.getItem("chausar.prefs") ?? "{}");
        localStorage.setItem("chausar.prefs", JSON.stringify({ ...prefs, language: "hi" }));
      });
    await page.setViewportSize({ width, height: 1000 });
    await page.reload();
    const main = page.getByRole("main");
    await expect(main.getByText("Water the plants")).toBeVisible();
    await expect(main.getByText("Ask which beds")).toBeVisible();
    await expect(main.getByText("Count the saplings")).toBeVisible();
    await expect(main.getByText("Ira Sen")).toBeVisible();
    await expect(main.getByText(/98000\s?00222/)).toBeVisible();
    await expect(main.getByText("Nursery today")).toBeVisible();
    await expect(
      main.getByText(language === "en" ? "This workflow is gone." : "यह वर्कफ़्लो अब नहीं है।"),
    ).toBeVisible();
    if (process.env.OUT)
      await main.screenshot({ path: `${process.env.OUT}/attached-${width}-${language}.png` });
    await main
      .getByRole("region", { name: "Ira Sen" })
      .getByRole("button", { name: language === "en" ? "Open" : "खोलें" })
      .click();
    await expect(page.getByRole("heading", { name: "Ira Sen" })).toBeVisible();
  });

/** A 2×2 picture, made here: PNG with one zlib-stored scanline per row. */
function png(): string {
  const crc = (b: Buffer) => {
    let c = ~0;
    for (const x of b) {
      c ^= x;
      for (let k = 0; k < 8; k++) c = (c >>> 1) ^ (0xedb88320 & -(c & 1));
    }
    return ~c >>> 0;
  };
  const chunk = (type: string, data: Buffer) => {
    const t = Buffer.concat([Buffer.from(type), data]);
    const len = Buffer.alloc(4);
    len.writeUInt32BE(data.length);
    const sum = Buffer.alloc(4);
    sum.writeUInt32BE(crc(t));
    return Buffer.concat([len, t, sum]);
  };
  const head = Buffer.alloc(13);
  head.writeUInt32BE(2, 0);
  head.writeUInt32BE(2, 4);
  head.set([8, 2, 0, 0, 0], 8);
  const rows = Buffer.from([0, 230, 120, 40, 230, 120, 40, 0, 40, 120, 230, 40, 120, 230]);
  return Buffer.concat([
    Buffer.from([137, 80, 78, 71, 13, 10, 26, 10]),
    chunk("IHDR", head),
    chunk("IDAT", deflateSync(rows)),
    chunk("IEND", Buffer.alloc(0)),
  ]).toString("base64");
}

for (const [language, width, scheme] of [
  ["en", 1440, "light"],
  ["hi", 390, "dark"],
] as const)
  test(`a picture and a video an agent shows are drawn in the message (${language}, ${width})`, async ({
    page,
    app,
  }) => {
    const ws = await app.workspace(`Neel Media ${language}`);
    const picture = (await app.call(
      "content.asset_import",
      { base64: png(), name: "Marigold garland.png", kind: "image" },
      ws,
    )) as { asset: { id: string } };
    // Invalid bytes replace the player with its retry action before it can take focus.
    await app.call("files.write", { path: "Shop tour.webm", base64: await recording(page) }, ws);
    const video = (await app.call(
      "content.asset_import",
      { file_path: "Shop tour.webm", name: "Shop tour.webm", kind: "video" },
      ws,
    )) as { asset: { id: string } };
    await app.open(page, "/", ws);
    await sendFromHome(page, "Hello");
    await page.waitForURL(/\/chat\//);
    const conversation = new URL(page.url()).pathname.split("/").pop() ?? "";
    await expect(page.getByRole("article").nth(1)).toBeVisible();
    await expect
      .poll(() => {
        const db = new DatabaseSync(`${app.home}/chausar.sqlite`, { readOnly: true });
        const r = db
          .prepare(
            "SELECT count(*) AS n FROM messages WHERE conversation_id=? AND sender='agent' AND state='complete'",
          )
          .get(conversation) as { n: number };
        db.close();
        return r.n;
      })
      .toBeGreaterThan(0);
    attach(app.home, conversation, [
      { kind: "asset", id: picture.asset.id },
      { kind: "asset", id: video.asset.id },
      // One that names nothing is left out and takes nothing down with it.
      { kind: "asset", id: "" },
    ]);
    await page.evaluate((l) => {
      const prefs = JSON.parse(localStorage.getItem("chausar.prefs") ?? "{}");
      localStorage.setItem("chausar.prefs", JSON.stringify({ ...prefs, language: l }));
    }, language);
    await page.setViewportSize({ width, height: 1000 });
    await page.emulateMedia({ colorScheme: scheme });
    await page.reload();
    const main = page.getByRole("main");
    const pic = main.getByRole("region", { name: "Marigold garland.png" });
    await expect(pic.getByRole("img")).toBeVisible();
    await expect
      .poll(() => pic.getByRole("img").evaluate((i: HTMLImageElement) => i.complete && i.naturalWidth))
      .toBeGreaterThan(0);
    const film = main.getByRole("region", { name: "Shop tour.webm" });
    const player = film.locator("video");
    await expect(player).toHaveAttribute("controls", "");
    await expect(player).toHaveJSProperty("videoWidth", 300);
    await expect.poll(() => player.evaluate((v: HTMLVideoElement) => v.readyState)).toBeGreaterThanOrEqual(2);
    if (process.env.OUT) await main.screenshot({ path: `${process.env.OUT}/media-${width}-${language}.png` });
    await player.focus();
    await expect(player).toBeFocused();
  });
