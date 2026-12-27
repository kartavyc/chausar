import { test as base, type Page } from "@playwright/test";
import { mkdtempSync, rmSync } from "node:fs";
import { createServer } from "node:http";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { DatabaseSync } from "node:sqlite";
import { startEngine, type World } from "./engine";
import { listenLocal } from "./loopback";
import { caller } from "./seed";

export const teams = {
  account: "10000000-2222-4333-8444-555555555555",
  email: "owner@example.invalid",
  peer: "20000000-2222-4333-8444-555555555555",
  name: "Example lantern maker",
  thread: "thr_fixture_teams",
};
export const lark = {
  app: "cli_fixture",
  bot: "ou_fixture_bot",
  peer: "ou_fixture_person",
  name: "Example lantern bot",
  secret: "fictional-app-secret",
  verification: "fictional-verification-token",
};

export const test = base.extend<{ engine: World }>({
  // oxlint-disable-next-line no-empty-pattern
  engine: async ({}, give) => {
    const bare = mkdtempSync(join(tmpdir(), "chausar-chat-fixture-"));
    // No forwarding. Even a regression that reaches for a provider can only reach this listener.
    const blocked = createServer((_req, res) => res.writeHead(502).end());
    blocked.on("connect", (_req, socket) => socket.end("HTTP/1.1 502 Bad Gateway\r\n\r\n"));
    let engine: World | undefined;
    try {
      const proxy = `http://127.0.0.1:${await listenLocal(blocked, 0)}`;
      engine = await startEngine(0, {
        ui: process.env.CHAUSAR_UI ?? new URL("../../dist", import.meta.url).pathname,
        env: {
          HOME: bare,
          PATH: "/usr/bin:/bin",
          CHAUSAR_KEY: "file",
          HTTP_PROXY: proxy,
          HTTPS_PROXY: proxy,
          ALL_PROXY: proxy,
          http_proxy: proxy,
          https_proxy: proxy,
          all_proxy: proxy,
          NO_PROXY: "localhost,127.0.0.1,::1",
          no_proxy: "localhost,127.0.0.1,::1",
        },
      });
      await give(engine);
    } finally {
      await engine?.kill();
      engine?.stop();
      blocked.closeAllConnections();
      blocked.close();
      rmSync(bare, { recursive: true, force: true, maxRetries: 10, retryDelay: 100 });
    }
  },
});

export async function desktop(page: Page, engine: World, workspace: string, token = engine.token) {
  await page.route(/^(?!http:\/\/127\.0\.0\.1:\d+\/)/, (route) => route.abort());
  await page.addInitScript(
    ([host, ws]) => {
      localStorage.setItem("chausar.workspace", JSON.stringify({ [host]: ws }));
      sessionStorage.setItem("chausar.window-workspace." + host, ws);
    },
    [new URL(engine.url).host, workspace] as const,
  );
  await page.goto(engine.url + "/#token=" + token);
  const nav = page.getByRole("navigation", { name: "Main", exact: true });
  const explore = page.getByRole("button", { name: "Look around first", exact: true });
  await nav.or(explore).first().waitFor();
  if (await explore.isVisible()) await explore.click();
  await nav.waitFor();
}

export async function pairMember(engine: World, workspace: string) {
  const { code } = (await engine.call("devices.pair_start", {
    role: "member",
    workspaces: [workspace],
  })) as { code: string };
  const response = await fetch(engine.url + "/api/pair", {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ code, name: "Fictional member's desktop" }),
  });
  const result = (await response.json()) as { ok?: { token: string } };
  if (!result.ok) throw new Error("Could not pair the fictional member");
  return { token: result.ok.token, call: caller(engine.url, result.ok.token) };
}

function write(home: string, apply: (db: DatabaseSync) => void) {
  const db = new DatabaseSync(join(home, "chausar.sqlite"));
  try {
    db.exec("PRAGMA busy_timeout = 4000; BEGIN IMMEDIATE");
    apply(db);
    db.exec("COMMIT");
  } finally {
    db.close();
  }
}

// Provider verification needs Graph. Start through the engine, then supply the
// verified account shape without creating an OAuth grant or making a Graph request.
export async function readyTeams(engine: World, workspace: string) {
  const { connection_id: id } = (await engine.call(
    "connections.start",
    {
      connector: "teams",
    },
    workspace,
  )) as { connection_id: string };
  write(engine.home, (db) => {
    db.prepare("UPDATE connections SET state='ready', account=?, scopes=? WHERE id=?").run(
      JSON.stringify({ id: teams.account, name: "Example Teams owner", email: teams.email }),
      JSON.stringify(["User.Read", "Chat.Read", "ChatMessage.Send"]),
      id,
    );
  });
  return id;
}

const enrollment = { id: "teams_sync_fixture", account: teams.account };

export function enrollTeams(home: string, id: string) {
  write(home, (db) => {
    const now = Date.now();
    db.prepare("UPDATE connections SET cursor=? WHERE id=?").run(
      JSON.stringify({ ...enrollment, after: now - 1000, checked_at: now }),
      id,
    );
  });
}

// Teams files messages only after a Graph poll verifies the enrollment. Reproduce
// those rows in the temporary DB, including provider provenance and reply identity.
export function fileTeams(home: string, workspace: string, id: string, n: 1 | 2, text: string) {
  const person = "prs_fixture_teams";
  const identity = "idt_fixture_teams";
  const message = `msg_fixture_teams_${n}`;
  const external = `teams-fixture-inbound-${n}`;
  write(home, (db) => {
    const now = Date.now();
    if (n === 1) {
      db.prepare(
        "INSERT INTO inbox_people(id,workspace_id,name,created_at,updated_at) VALUES(?,?,?,?,?)",
      ).run(person, workspace, teams.name, now, now);
      db.prepare(
        "INSERT INTO inbox_identities(id,workspace_id,person_id,channel,address,name,created_at) VALUES(?,?,?,'teams',?,?,?)",
      ).run(identity, workspace, person, teams.peer, teams.name, now);
      db.prepare(
        `INSERT INTO inbox_threads(id,workspace_id,channel,connection_id,external_thread,person_id,reply_identity,group_chat,state,
          last_inbound_at,last_message_at,unread,created_at,updated_at) VALUES(?,?,'teams',?,?,?,?,0,'open',?,?,0,?,?)`,
      ).run(teams.thread, workspace, id, "19:fixture@unq.gbl.spaces", person, identity, now, now, now, now);
    } else {
      db.prepare(
        "UPDATE inbox_threads SET last_inbound_at=?,last_message_at=?,updated_at=?,unread=unread+1 WHERE id=?",
      ).run(now, now, now, teams.thread);
    }
    db.prepare(
      `INSERT INTO inbox_messages(id,workspace_id,thread_id,direction,author,identity_id,text,attachments,external_id,sent_at,received_at,meta)
       VALUES(?,?,?,'in',?,?,?,'[]',?,?,?,?)`,
    ).run(
      message,
      workspace,
      teams.thread,
      identity,
      identity,
      text,
      external,
      now,
      now,
      JSON.stringify({ teams_enrollment: enrollment.id, teams_message: `fixture-evidence-${n}` }),
    );
    db.prepare("INSERT INTO inbox_seen(workspace_id,source,external_id,message_id,at) VALUES(?,?,?,?,?)").run(
      workspace,
      `teams:${teams.account}`,
      external,
      message,
      now,
    );
  });
}

// The form stored only fictional credentials through the real vault before the
// proxy blocked verification. Supply the bot identity that verification would return.
export function readyLark(home: string, id: string) {
  write(home, (db) => {
    db.prepare("UPDATE connections SET state='ready', problem=NULL, account=? WHERE id=?").run(
      JSON.stringify({ id: `lark:${lark.app}:${lark.bot}`, name: lark.name }),
      id,
    );
  });
}

export async function larkMessage(
  engine: World,
  id: string,
  n: number,
  text: string,
  { peer = lark.peer, token = lark.verification, chatType = "p2p" } = {},
) {
  return fetch(engine.url + `/hooks/connect/lark/${id}`, {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({
      schema: "2.0",
      header: { app_id: lark.app, event_type: "im.message.receive_v1", token, event_id: `event_${n}` },
      event: {
        sender: { sender_id: { open_id: peer }, sender_type: "user" },
        message: {
          message_id: `om_fixture_${n}`,
          chat_id: "oc_fixture",
          chat_type: chatType,
          message_type: "text",
          create_time: String(Date.now()),
          content: JSON.stringify({ text }),
        },
      },
    }),
  });
}
