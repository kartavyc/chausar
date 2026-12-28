import { createHash } from "node:crypto";
import { readFile } from "node:fs/promises";
import { join } from "node:path";
import { DatabaseSync } from "node:sqlite";
import type { Conversation, File, Me, Part } from "../../src/contracts";
import { expect, test, type Stage } from "./fixtures";
import { pairMember } from "./pair-member";

const day = "2025-05-17";
const start = Date.parse(`${day}T00:00:00+05:30`);
const nextDay = Date.parse("2025-05-18T00:00:00+05:30");
test.use({ timezoneId: "Asia/Kolkata" });

function chat(app: Stage, workspace: string, agent: string, title: string) {
  return app.call(
    "conversations.create",
    { title, kind: "direct", agent_ids: [agent] },
    workspace,
  ) as Promise<Conversation>;
}

// Seed finished replies so the history has fixed timestamps and needs no model calls.
function seedReplies<T>(app: Stage, seed: (db: DatabaseSync) => T): T {
  const db = new DatabaseSync(join(app.home, "chausar.sqlite"));
  try {
    db.exec("PRAGMA busy_timeout=4000; BEGIN IMMEDIATE");
    const result = seed(db);
    db.exec("COMMIT");
    return result;
  } finally {
    db.close();
  }
}

function reply(
  db: DatabaseSync,
  source: Conversation,
  at: number,
  output: Part,
  sender: "agent" | "owner" = "agent",
) {
  const id = "msg_" + createHash("sha256").update(`${source.id}/${at}`).digest("hex").slice(0, 32);
  db.prepare(
    `INSERT INTO messages(id,workspace_id,conversation_id,sender,agent_id,state,text,created_at,updated_at)
     VALUES(?,?,?,?,?,'complete','Results from the print review.',?,?)`,
  ).run(id, source.workspace_id, source.id, sender, sender === "agent" ? source.agent_ids[0]! : null, at, at);
  const part = db.prepare("INSERT INTO message_parts(message_id,idx,body) VALUES(?,?,?)");
  part.run(id, 0, JSON.stringify({ type: "text", text: "Results from the print review." }));
  part.run(id, 1, JSON.stringify(output));
  return id;
}

const attachment = (file: File): Part => ({
  type: "file",
  file_id: file.id,
  name: file.name,
  mime: file.mime,
  size: file.size,
  version: file.version,
  sha256: file.sha256,
});

function assignFile(db: DatabaseSync, file: File, agent: string) {
  db.prepare("UPDATE file_versions SET by=?,at=? WHERE file_id=? AND version=?").run(
    `agent:${agent}`,
    start,
    file.id,
    file.version,
  );
}

function table(title: string, batch: string): Part {
  return {
    type: "view",
    spec: {
      type: "stack",
      items: [
        { type: "text", text: title, size: "heading" },
        {
          type: "row",
          items: [{ type: "table", columns: [{ key: "batch", label: "Batch" }], rows: [{ batch }] }],
        },
      ],
    },
  };
}

test("Files finds results across chats and opens the saved outputs for a filtered day", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Print lab history");
  const { id: proofreader } = (await app.call("agents.create", { name: "Tavi Proofreader" }, ws)) as {
    id: string;
  };
  const { id: reviewer } = (await app.call("agents.create", { name: "Milo Reviewer" }, ws)) as { id: string };
  const proofs = await chat(app, ws, proofreader, "Proof review");
  const batches = await chat(app, ws, reviewer, "Batch review");
  const original = "Approved proof for the violet label.";
  const latest = "Later proof for the amber label.";
  const path = "Proof notes.txt";
  const file = (await app.call("files.write", { path, text: original }, ws)) as File;
  await app.call("files.write", { path, text: latest, expect_version: file.version }, ws);
  await app.call("files.write", { path: "Unattached owner notes.txt", text: "Loose notes." }, ws);

  const batchReply = seedReplies(app, (db) => {
    // The saved revision and its bytes come from Files. Attribute that revision to its fixture author.
    assignFile(db, file, proofreader);
    reply(db, batches, start - 1, table("Previous day tally", "Copper labels"));
    reply(db, proofs, start, attachment(file));
    reply(db, batches, start + 60_000, table("Owner's own tally", "Owner labels"), "owner");
    const selected = reply(db, batches, nextDay - 1, table("Batch tally", "Violet labels"));
    reply(db, batches, nextDay, table("Next day tally", "Amber labels"));
    return selected;
  });

  const operations: string[] = [];
  await page.routeWebSocket("**/rpc", (socket) => {
    const engine = socket.connectToServer();
    socket.onMessage((raw) => {
      const request = JSON.parse(raw.toString());
      if (typeof request.op === "string") operations.push(request.op);
      engine.send(raw);
    });
  });
  await app.open(page, "/files", ws);
  await page.getByRole("link", { name: "Agent results", exact: true }).click();
  const results = page.getByRole("list", { name: "Agent results", exact: true });
  const rows = results.getByRole("listitem");
  await expect(rows).toHaveCount(4);
  // The engine reserves /files/{id} for byte downloads. Direct navigation must still serve the UI.
  expect((await page.reload())?.ok()).toBe(true);
  await expect(rows).toHaveCount(4);
  await expect(rows).toContainText(["Next day tally", "Batch tally", path, "Previous day tally"]);
  await expect(results).not.toContainText(/Owner's own tally|Unattached owner notes/);
  await expect(rows.filter({ hasText: path })).toContainText("Tavi Proofreader");
  await expect(rows.filter({ hasText: "Batch tally" })).toContainText("Milo Reviewer");

  await page.getByLabel("Created from", { exact: true }).fill(day);
  await expect(rows).toHaveCount(3);
  await expect(rows).toContainText(["Next day tally", "Batch tally", path]);
  await page.getByLabel("Created through", { exact: true }).fill(day);
  await expect(rows).toHaveCount(2);
  await expect(rows).toContainText(["Batch tally", path]);

  await results.getByRole("button", { name: `Open result ${path}`, exact: true }).click();
  const filePreview = page.getByRole("dialog", { name: path, exact: true });
  await expect(filePreview.getByText(original, { exact: true })).toBeVisible();
  await expect(filePreview).toContainText("Version 1");
  await expect(filePreview).not.toContainText(latest);
  const transfer = page.waitForRequest((request) => new URL(request.url()).pathname === `/files/${file.id}`);
  const download = page.waitForEvent("download");
  await filePreview.getByRole("button", { name: "Download this version" }).click();
  const requested = new URL((await transfer).url());
  expect(requested.searchParams.get("link")).toBeTruthy();
  expect(requested.searchParams.get("v")).toBe(String(file.version));
  const saved = await download;
  expect(saved.suggestedFilename()).toBe(path);
  expect(await readFile(await saved.path(), "utf8")).toBe(original);
  await page.keyboard.press("Escape");
  await expect(filePreview).toBeHidden();
  await expect(rows).toHaveCount(2);

  await results.getByRole("button", { name: "Open result Batch tally", exact: true }).click();
  const tablePreview = page.getByRole("dialog", { name: "Batch tally", exact: true });
  await expect(tablePreview.getByRole("cell", { name: "Violet labels", exact: true })).toBeVisible();
  await expect(tablePreview).not.toContainText(/Copper labels|Amber labels|Owner labels/);
  expect(operations).toContain("files.agent_result");
  expect(operations).not.toContain("messages.get");
  expect(operations).not.toContain("files.preview");
  await tablePreview.getByRole("link", { name: "Go to source message in Batch review" }).click();
  await expect(page).toHaveURL(`${app.url}/chat/${batches.id}?message=${batchReply}`);
  await expect(page.locator(`article#${batchReply}`)).toContainText("Results from the print review.");
});

test("Files respects the workspace, private chat audience, and selected-agent grants", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Shared print lab");
  const other = await app.workspace("Separate print lab");
  const { id: reviewer } = (await app.call("agents.create", { name: "Nila Reviewer" }, ws)) as { id: string };
  const { id: archivist } = (await app.call("agents.create", { name: "Sora Archivist" }, other)) as {
    id: string;
  };
  const shared = await chat(app, ws, reviewer, "Shared proof review");
  const privateChat = await chat(app, ws, reviewer, "Owner proof review");
  const unrelated = await chat(app, other, archivist, "Separate proof review");
  seedReplies(app, (db) => {
    // This is the saved binding for the owner's private model-client chat with this agent.
    const binding = createHash("sha256").update(`${ws}\0owner\0${reviewer}`).digest("hex");
    db.prepare("UPDATE conversations SET origin=? WHERE id=?").run(`model-client:${binding}`, privateChat.id);
    reply(db, shared, start, table("Shared proof tally", "Green labels"));
    reply(db, privateChat, start + 1, table("Confidential proof tally", "Blue labels"));
    reply(db, unrelated, start + 2, table("Confidential archive tally", "Red labels"));
  });
  const ownerNames = async (workspace: string) =>
    ((await app.call("files.agent_results", {}, workspace)) as { items: { name: string }[] }).items.map(
      (item) => item.name,
    );
  expect(await ownerNames(ws)).toEqual(["Confidential proof tally", "Shared proof tally"]);
  expect(await ownerNames(other)).toEqual(["Confidential archive tally"]);

  const member = await pairMember(app, ws);
  await page.addInitScript(([host, id]) => sessionStorage.setItem("chausar.window-workspace." + host, id), [
    new URL(app.url).host,
    ws,
  ] as const);
  await page.goto(`${app.url}/#token=${member.token}`);
  await expect(page.getByRole("main").first()).toBeVisible();
  await page.goto(`${app.url}/files`);
  const entry = page.getByRole("link", { name: "Agent results", exact: true });
  await entry.click();
  const results = page.getByRole("list", { name: "Agent results", exact: true });
  await expect(results.getByRole("listitem")).toHaveCount(1);
  await expect(results).toContainText("Shared proof tally");
  await expect(results.getByRole("link")).toHaveAccessibleName("Go to source message in Shared proof review");
  await page.getByPlaceholder("Search result names").fill("confidential");
  await expect(page.getByText("No results match these filters.", { exact: true })).toBeVisible();
  await expect(results).toHaveCount(0);
  await expect(member.call("files.agent_results", {}, other)).rejects.toThrow(
    "That is not in this workspace.",
  );
  await page.getByRole("button", { name: "Clear filters", exact: true }).click();
  await expect(results).toContainText("Shared proof tally");
  await results.getByRole("button", { name: "Open result Shared proof tally" }).click();
  const preview = page.getByRole("dialog", { name: "Shared proof tally" });
  await expect(preview.getByRole("cell", { name: "Green labels" })).toBeVisible();

  const me = (await member.call("people.me", {}, ws)) as Me;
  await app.call("devices.set_agents", {
    id: me.device_id,
    workspace_id: ws,
    agents: { [reviewer]: "view" },
  });
  await expect(member.call("files.agent_results", {}, ws)).rejects.toThrow(
    "Agent assignments do not include this action.",
  );
  await expect(page.getByText("Agent results are unavailable here.", { exact: true })).toBeVisible();
  await expect(preview).toHaveCount(0);
  await expect(results).toHaveCount(0);
  await expect(page.getByPlaceholder("Search result names")).toHaveCount(0);
});

for (const revoked of ["workspace", "privacy"] as const) {
  test(`Files refuses a result download after ${revoked} access changes`, async ({ app, page, request }) => {
    const ws = await app.workspace("Proof delivery fixture");
    const other = await app.workspace("Separate delivery fixture");
    const { id: reviewer } = (await app.call("agents.create", { name: "Press reviewer" }, ws)) as {
      id: string;
    };
    const { id: subject } = (await app.call(
      "objects.create",
      { type: "person", fields: { name: "Mira Fixture", email: "mira@example.test" } },
      ws,
    )) as { id: string };
    const proof = await chat(app, ws, reviewer, "Proof delivery");
    const name = "Violet label proofs.txt";
    const original = "Proof plate approved for a short run.";
    const file = (await app.call("files.write", { path: name, text: original }, ws)) as File;
    seedReplies(app, (db) => {
      db.prepare("UPDATE conversations SET about=? WHERE id=?").run(
        JSON.stringify({ type: "person", id: subject }),
        proof.id,
      );
      assignFile(db, file, reviewer);
      reply(db, proof, start, attachment(file));
    });

    const member = await pairMember(app, ws);
    const me = (await member.call("people.me", {}, ws)) as Me;
    await page.addInitScript(([host, id]) => sessionStorage.setItem("chausar.window-workspace." + host, id), [
      new URL(app.url).host,
      ws,
    ] as const);
    await page.goto(`${app.url}/#token=${member.token}`);
    await expect(page.getByRole("main").first()).toBeVisible();
    await page.goto(`${app.url}/files`);
    await page.getByRole("link", { name: "Agent results", exact: true }).click();
    await page.getByRole("button", { name: `Open result ${name}`, exact: true }).click();
    const preview = page.getByRole("dialog", { name, exact: true });
    await expect(preview.getByText(original, { exact: true })).toBeVisible();

    // Hold the byte request on the wire while the owner changes access in the real engine.
    const downloads: string[] = [];
    page.on("download", (download) => downloads.push(download.suggestedFilename()));
    const path = `/files/${file.id}`;
    const headers = { authorization: `Bearer ${member.token}`, "x-chausar-workspace": ws };
    let status: number | undefined;
    await page.route(
      (url) => url.pathname === path,
      async (route) => {
        try {
          const url = route.request().url();
          expect(new URL(url).searchParams.get("link")).toBeTruthy();
          if (revoked === "workspace")
            await app.call("devices.set_workspaces", { id: me.device_id, workspaces: [other] });
          else await app.call("privacy.forget", { subject }, ws);
          // The browser may cancel after receiving the change. Check the server with the same
          // request URL and reader regardless of whether the browser is still waiting.
          const response = await request.get(url, { headers });
          status = response.status();
        } finally {
          await route.abort().catch(() => {});
        }
      },
      { times: 1 },
    );
    await preview.getByRole("button", { name: "Download this version" }).click();
    await expect.poll(() => status).toBe(404);
    await expect(preview).toHaveCount(0);
    await expect(page.getByText(original, { exact: true })).toHaveCount(0);
    expect(downloads).toEqual([]);
    if (revoked === "privacy") {
      const generic = await request.get(`${app.url}${path}?v=${file.version}`, { headers });
      expect(generic.ok()).toBe(true);
      expect(await generic.text()).toBe(original);
    }
  });
}
