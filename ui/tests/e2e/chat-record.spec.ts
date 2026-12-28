import { readFile } from "node:fs/promises";
import { join } from "node:path";
import { DatabaseSync } from "node:sqlite";
import type { Conversation, Me, Message, Part } from "../../src/contracts";
import { expect, test, type Stage } from "./fixtures";
import { pairMember } from "./pair-member";

async function fixture(app: Stage, title: string) {
  const workspace = await app.workspace("Workshop download");
  const { id: sana } = (await app.call("agents.create", { name: "Sana" }, workspace)) as { id: string };
  const { id: jai } = (await app.call("agents.create", { name: "Jai" }, workspace)) as { id: string };
  const { id: chat } = (await app.call(
    "conversations.create",
    { title, kind: "group", agent_ids: [sana, jai] },
    workspace,
  )) as Conversation;
  const member = await pairMember(app, workspace);
  const { device_id: person } = (await member.call("people.me", {}, workspace)) as Me;
  const db = new DatabaseSync(join(app.home, "chausar.sqlite"));
  const start = Date.UTC(2026, 5, 1, 9);
  try {
    db.exec("PRAGMA busy_timeout=4000; BEGIN IMMEDIATE");
    const insert = db.prepare(
      `INSERT INTO messages(id,workspace_id,conversation_id,sender,agent_id,device_id,state,text,reply_to,pinned,created_at,updated_at)
       VALUES(?,?,?,?,?,?,'complete',?,?,?,?,?)`,
    );
    const addPart = db.prepare("INSERT INTO message_parts(message_id,idx,body) VALUES(?,?,?)");
    const save = (i: number, sender: Message["sender"], parts: Part[], reply?: number, pin = false) => {
      const id = `msg_${chat}_${i}`;
      const text = parts
        .flatMap((part) => (part.type === "text" || part.type === "team_post" ? [part.text] : []))
        .join("\n");
      const at = start + i * 60_000;
      insert.run(
        id,
        workspace,
        chat,
        sender.kind,
        sender.kind === "agent" ? sender.agent_id : null,
        sender.kind === "person" ? sender.device_id : null,
        text,
        reply ? `msg_${chat}_${reply}` : null,
        Number(pin),
        at,
        at,
      );
      parts.forEach((p, idx) => addPart.run(id, idx, JSON.stringify(p)));
    };
    save(1, { kind: "owner" }, [{ type: "team_post", text: "First post places the signs." }]);
    save(
      2,
      { kind: "person", device_id: person! },
      [{ type: "team_post", text: "I'll mark the hallway." }],
      1,
    );
    save(3, { kind: "person", device_id: person! }, [
      {
        type: "team_post",
        text: "",
        attachments: [
          {
            file_id: "unused-file-id",
            version: 2,
            sha256: "unused-hash",
            name: "../plan.pdf",
            mime: "application/pdf",
            size: 50,
          },
        ],
      },
    ]);
    for (let i = 4; i <= 240; i++) save(i, { kind: "owner" }, [{ type: "text", text: `Progress ${i}.` }]);
    save(241, { kind: "agent", agent_id: jai }, [{ type: "text", text: "Jai checked the doors." }]);
    save(
      242,
      { kind: "agent", agent_id: sana },
      [
        { type: "text", text: "The hall is ready." },
        {
          type: "question",
          id: "qst_fixture",
          text: "When do we open?",
          options: ["Friday", "Monday"],
          answer: "Friday",
          answered_by: { kind: "person", device_id: person! },
        },
        {
          type: "view",
          spec: {
            type: "table",
            columns: [
              { key: "room", label: "Hall" },
              { key: "count", label: "Seats" },
            ],
            rows: [{ room: "Main hall", count: 36, extra: "hidden layout data" }],
          },
        },
        { type: "thinking", text: "synthetic hidden reasoning" },
      ],
      undefined,
      true,
    );
    db.exec("COMMIT");
  } finally {
    db.close();
  }
  // Open at the newest message so the older, exported pages start off screen.
  await app.call("conversations.read", { id: chat }, workspace);
  return { workspace, chat };
}

for (const language of [
  {
    code: "en",
    title: "Workshop plan",
    owner: "Workspace owner",
    menu: "More for this conversation",
    download: "Download conversation",
    pinned: "Pinned",
    answered: "Answered by",
  },
  {
    code: "hi",
    title: "कार्यशाला की योजना",
    owner: "वर्कस्पेस का मालिक",
    menu: "इस बातचीत के लिए और",
    download: "बातचीत डाउनलोड करें",
    pinned: "पिन किया हुआ",
    answered: "ने जवाब दिया",
  },
]) {
  test(`desktop downloads the full team transcript in ${language.code}`, async ({ app, page }) => {
    const { workspace, chat } = await fixture(app, language.title);
    await page.setViewportSize({ width: 1440, height: 900 });
    await page.addInitScript(
      (code) => localStorage.setItem("chausar.prefs", JSON.stringify({ language: code })),
      language.code,
    );
    await app.open(page, `/chat/${chat}`, workspace);
    await expect(page.getByText("The hall is ready.", { exact: true })).toBeVisible();
    await expect(page.getByText("First post places the signs.", { exact: true })).toHaveCount(0);
    await page.getByRole("button", { name: language.menu, exact: true }).click();
    const ready = page.waitForEvent("download");
    await page.getByRole("menuitem", { name: new RegExp(language.download) }).click();
    const download = await ready;
    expect(download.suggestedFilename()).toBe(`${language.title}.md`);
    const transcript = await readFile(await download.path(), "utf8");
    expect(transcript).toContain(`# ${language.title}\n`);
    expect(transcript).toContain(`## ${language.owner} · 2026-06-01 09:01 UTC`);
    expect(transcript).toContain("## Fictional member's desktop · 2026-06-01 09:02 UTC");
    expect(transcript).toContain("## Fictional member's desktop · 2026-06-01 09:03 UTC");
    expect(transcript).toContain("I'll mark the hallway.");
    expect(transcript).toContain(`## Sana · 2026-06-01 13:02 UTC · ${language.pinned}`);
    expect(transcript).toContain("## Jai · 2026-06-01 13:01 UTC");
    expect(transcript).toContain(language.answered);
    expect(transcript).toContain("Hall | Seats\nMain hall | 36");
    expect(transcript).not.toContain("hidden layout data");
    expect(transcript).toContain("- [x] A. Friday\n- [ ] B. Monday");
    expect(transcript).toContain("- `plan.pdf`");
    expect(transcript).not.toMatch(/unused-file-id|unused-hash|synthetic hidden reasoning|\.\.\/plan\.pdf/);
    expect(transcript.match(/^Progress \d+\.$/gm)).toEqual(
      Array.from({ length: 237 }, (_, i) => `Progress ${i + 4}.`),
    );
    expect(transcript.indexOf("First post places the signs.")).toBeGreaterThan(0);
    expect(transcript.indexOf("First post places the signs.")).toBeLessThan(
      transcript.indexOf("I'll mark the hallway."),
    );
  });
}

for (const change of ["edit", "remove"] as const) {
  test(`a buffered message cannot survive a concurrent ${change} in a desktop download`, async ({
    app,
    page,
  }) => {
    const { workspace, chat } = await fixture(app, "Workshop record");
    let release: (() => void) | undefined;
    let exporting = false;
    await page.routeWebSocket("**/rpc", (socket) => {
      const server = socket.connectToServer();
      socket.onMessage((raw) => {
        const req = JSON.parse(raw.toString());
        if (req.op === "messages.record_revision" && req.input.conversation_id === chat) exporting = true;
        if (
          exporting &&
          !release &&
          req.op === "messages.list" &&
          req.input.conversation_id === chat &&
          req.input.limit === 100 &&
          req.input.before
        ) {
          release = () => server.send(raw);
          return;
        }
        server.send(raw);
      });
    });
    await app.open(page, `/chat/${chat}`, workspace);
    const files: string[] = [];
    page.on("download", (file) => files.push(file.suggestedFilename()));
    await expect(page.getByText("Progress 240.", { exact: true })).toBeVisible();
    await page.getByRole("button", { name: "More for this conversation", exact: true }).click();
    await page.getByRole("menuitem", { name: /Download conversation/ }).click();
    await expect.poll(() => !!release).toBe(true);
    const id = `msg_${chat}_240`;
    if (change === "edit")
      await app.call("messages.edit", { id, text: "Updated before download." }, workspace);
    else await app.call("messages.remove", { id }, workspace);
    release?.();
    await expect(
      page.getByText("The conversation changed. Open it again to download it.", { exact: true }),
    ).toBeVisible();
    expect(files).toEqual([]);
    await page.getByRole("button", { name: "More for this conversation", exact: true }).click();
    const ready = page.waitForEvent("download");
    await page.getByRole("menuitem", { name: /Download conversation/ }).click();
    const transcript = await readFile(await (await ready).path(), "utf8");
    expect(transcript).not.toContain("Progress 240.");
    expect(transcript).toContain("Progress 239.");
    if (change === "edit") expect(transcript).toContain("Updated before download.");
  });
}
