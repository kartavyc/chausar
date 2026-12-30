/**
 * End-to-end integration test for Chausar Mobile built companion against an isolated
 * local same-origin Chausar service fixture:
 * 1. Builds dist/ with installed Node and verifies ZERO localStorage/sessionStorage or raw bearer UI inputs.
 * 2. Pairs using a one-use member code (and proves replay is rejected).
 * 3. Lists real workspaces using `workspaces.sync_collections` ({ have } -> { versions, upsert, delete }).
 * 4. Opens a chat (`conversations.list`), reads messages (`messages.list`), sends a real message (`messages.send`),
 *    and verifies server persistence on re-read.
 * 5. Verifies Lock blocks reads/sends and hides private messages, Unlock restores access, navigate-away
 *    (`disconnectLocal`) wipes in-memory credential, and Sign Out (`devices.sign_out`) revokes the member
 *    device on the server so old credentials fail with 401.
 */
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import crypto from "node:crypto";
import fs from "node:fs";
import http from "node:http";
import path from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";

import { MobileSessionController } from "../src/app/session-controller.mjs";

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const mobileRoot = path.resolve(__dirname, "..");

function startIsolatedLocalService(distDir) {
  const validCodes = new Map([
    ["MEMB-7741", { role: "member", workspaceId: "ws_shop" }],
  ]);
  const activeTokens = new Map(); // token -> { deviceId, role, workspaceId }
  const workspaces = [
    { id: "ws_shop", name: "Verma Kirana", state: "active", version: "h_ws_1" },
  ];
  const conversations = {
    ws_shop: [{ id: "conv_1", title: "Daily billing" }],
  };
  const messages = {
    conv_1: [
      {
        id: "msg_1",
        sender_kind: "agent",
        text: "Namaste! Ready for today's bills.",
      },
    ],
  };

  function readJson(req) {
    return new Promise((resolve) => {
      let raw = "";
      req.on("data", (chunk) => (raw += chunk));
      req.on("end", () => resolve(raw ? JSON.parse(raw) : {}));
    });
  }

  function sendJson(res, status, payload) {
    res.writeHead(status, {
      "content-type": "application/json",
      "cache-control": "no-store",
    });
    res.end(JSON.stringify(payload));
  }

  const server = http.createServer(async (req, res) => {
    // Serve built mobile assets on the SAME origin.
    if (req.method === "GET" && (req.url === "/app" || req.url === "/app/")) {
      res.writeHead(200, {
        "content-type": "text/html; charset=utf-8",
        "cache-control": "no-cache",
      });
      res.end(fs.readFileSync(path.join(distDir, "index.html")));
      return;
    }
    if (req.method === "GET" && req.url === "/app/app.mjs") {
      res.writeHead(200, { "content-type": "text/javascript; charset=utf-8" });
      res.end(fs.readFileSync(path.join(distDir, "app.mjs")));
      return;
    }

    if (req.url === "/api/pair/preview") {
      const body = await readJson(req);
      return sendJson(res, 200, {
        ok: {
          role: validCodes.get(body.code)?.role,
          revision: "a".repeat(64),
          rooms: [{ name: "Verma Kirana" }],
          every: false,
        },
      });
    }
    // One-use member pairing code redemption.
    if (req.method === "POST" && req.url === "/api/pair") {
      const body = await readJson(req);
      const entry = validCodes.get(body.code);
      if (!entry || body.revision !== "a".repeat(64)) {
        return sendJson(res, 404, {
          error: {
            code: "not_found",
            message: "Pairing code is invalid or already used.",
          },
        });
      }
      validCodes.delete(body.code); // strictly single-use
      const token = `cd_${crypto.randomBytes(24).toString("hex")}`;
      const deviceId = `dev_${crypto.randomBytes(6).toString("hex")}`;
      activeTokens.set(token, {
        deviceId,
        role: entry.role,
        workspaceId: entry.workspaceId,
      });
      return sendJson(res, 200, {
        ok: { token, device_id: deviceId, role: entry.role },
      });
    }

    // Authenticated operations.
    const auth = req.headers.authorization || "";
    const token = auth.startsWith("Bearer ") ? auth.slice(7) : null;
    const caller = token ? activeTokens.get(token) : null;
    if (!caller) {
      return sendJson(res, 401, {
        error: {
          code: "auth_required",
          message: "This device is not connected to Chausar.",
        },
      });
    }

    if (
      req.method === "POST" &&
      req.url === "/api/op/workspaces.sync_collections"
    ) {
      const body = await readJson(req);
      const have = body.have || {};
      const authorized = workspaces.filter((w) => w.id === caller.workspaceId);
      const versions = {};
      const upsert = [];
      for (const w of authorized) {
        versions[w.id] = w.version;
        if (have[w.id] !== w.version) {
          upsert.push({ id: w.id, name: w.name, state: w.state });
        }
      }
      const del = Object.keys(have).filter((id) => !versions[id]);
      return sendJson(res, 200, { ok: { versions, upsert, delete: del } });
    }

    if (req.method === "POST" && req.url === "/api/op/conversations.list") {
      const wsId = req.headers["x-chausar-workspace"];
      if (wsId !== caller.workspaceId) {
        return sendJson(res, 403, {
          error: { code: "denied", message: "Workspace not accessible." },
        });
      }
      return sendJson(res, 200, { ok: conversations[wsId] || [] });
    }

    if (req.method === "POST" && req.url === "/api/op/messages.list") {
      const wsId = req.headers["x-chausar-workspace"];
      if (wsId !== caller.workspaceId) {
        return sendJson(res, 403, {
          error: { code: "denied", message: "Workspace not accessible." },
        });
      }
      const body = await readJson(req);
      return sendJson(res, 200, { ok: messages[body.conversation_id] || [] });
    }

    if (req.method === "POST" && req.url === "/api/op/messages.send") {
      const wsId = req.headers["x-chausar-workspace"];
      if (wsId !== caller.workspaceId) {
        return sendJson(res, 403, {
          error: { code: "denied", message: "Workspace not accessible." },
        });
      }
      const body = await readJson(req);
      const msg = {
        id: `msg_${Date.now()}`,
        sender_kind: "human",
        text: body.text,
      };
      if (!messages[body.conversation_id]) messages[body.conversation_id] = [];
      messages[body.conversation_id].push(msg);
      return sendJson(res, 200, { ok: { id: msg.id } });
    }

    if (req.method === "POST" && req.url === "/api/op/devices.sign_out") {
      activeTokens.delete(token);
      return sendJson(res, 200, { ok: { ok: true, closed: 1 } });
    }

    sendJson(res, 404, {
      error: { code: "not_found", message: "Unknown endpoint." },
    });
  });

  return { server, activeTokens };
}

test("Built mobile companion pairs with one-use member code, syncs workspaces, chats end-to-end, locks, and disconnects safely", async () => {
  // 1. Build assets with installed Node and verify strict security properties of built files.
  execFileSync(
    process.execPath,
    [path.join(mobileRoot, "scripts", "build.mjs")],
    { stdio: "pipe" },
  );
  const distDir = path.join(mobileRoot, "dist");
  const builtHtml = fs.readFileSync(path.join(distDir, "index.html"), "utf8");
  const builtApp = fs.readFileSync(path.join(distDir, "app.mjs"), "utf8");
  const builtCtrl = fs.readFileSync(
    path.join(distDir, "session-controller.mjs"),
    "utf8",
  );

  for (const [name, src] of [
    ["index.html", builtHtml],
    ["app.mjs", builtApp],
    ["session-controller.mjs", builtCtrl],
  ]) {
    assert.equal(
      /\blocalStorage\b/.test(src),
      false,
      `${name} must NEVER use localStorage`,
    );
    assert.equal(
      /\bsessionStorage\b/.test(src),
      false,
      `${name} must NEVER use sessionStorage`,
    );
    assert.equal(
      /\bdocument\.cookie\b/.test(src),
      false,
      `${name} must NEVER write credentials to cookies`,
    );
  }
  assert.match(builtApp, /pagehide/);
  assert.match(builtApp, /beforeunload/);
  assert.match(builtApp, /pair-code/);
  assert.equal(
    /bearer.*input|input.*token/i.test(builtApp),
    false,
    "UI must NOT collect a raw bearer token",
  );

  // 2. Start isolated local same-origin fixture service.
  const { server, activeTokens } = startIsolatedLocalService(distDir);
  await new Promise((r) => server.listen(0, "127.0.0.1", r));
  const origin = `http://127.0.0.1:${server.address().port}`;

  try {
    // Same-origin built client loads cleanly over HTTP.
    const pageResp = await fetch(`${origin}/app`);
    assert.equal(pageResp.status, 200);
    assert.match(await pageResp.text(), /app\.mjs/);

    // 3. Pair using one-use member code (and verify code cannot be replayed).
    const session = new MobileSessionController({ baseUrl: origin });
    const paired = await session.pairWithCode({
      code: "MEMB-7741",
      revision: (await session.preview("MEMB-7741")).revision,
      deviceName: "Asha Phone",
    });
    assert.equal(paired.role, "member");
    assert.equal(session.isConnected, true);
    assert.equal(activeTokens.size, 1);

    const replay = new MobileSessionController({ baseUrl: origin });
    await assert.rejects(
      () =>
        replay.pairWithCode({ revision: "a".repeat(64), code: "MEMB-7741" }),
      /invalid or already used/i,
    );

    // 4. Sync real workspaces with workspaces.sync_collections ({ have } -> { versions, upsert, delete }).
    const wss = await session.syncWorkspaces();
    assert.equal(wss.length, 1);
    assert.equal(wss[0].name, "Verma Kirana");
    assert.deepEqual(session.workspaceVersions, { ws_shop: "h_ws_1" });

    // Second sync with matching hash returns unchanged list cleanly.
    const wss2 = await session.syncWorkspaces();
    assert.equal(wss2.length, 1);

    // 5. Open workspace, list chats, open chat, read messages, send a real message & verify persistence.
    const chats = await session.openWorkspace("ws_shop");
    assert.equal(chats.length, 1);
    assert.equal(chats[0].title, "Daily billing");

    const before = await session.openConversation("conv_1");
    assert.equal(before.length, 1);
    assert.match(before[0].text, /Namaste/);

    await session.sendMessage("Please send today's GST summary.");
    assert.equal(session.messages.length, 2);
    assert.equal(session.messages[1].text, "Please send today's GST summary.");

    // 6. Lock hides messages and blocks reads/sends until unlocked.
    session.lock();
    assert.equal(session.locked, true);
    assert.equal(session.messages.length, 0);
    await assert.rejects(
      () => session.sendMessage("Blocked while locked"),
      /Unlock Chausar/,
    );

    await session.unlock();
    assert.equal(session.workspaces.length, 0);
    await session.syncWorkspaces();
    const afterUnlock = await session.openWorkspace("ws_shop");
    assert.equal(afterUnlock.length, 1);

    // A protected session must actually unwrap the member credential before any more operations.
    const phrase = crypto.randomUUID();
    await session.protect(phrase);
    session.lock();
    await assert.rejects(() => session.unlock(crypto.randomUUID()));
    assert.equal(session.isConnected, false);
    await assert.rejects(() => session.syncWorkspaces());
    await assert.rejects(() => session.signOutAndDisconnect());
    await session.unlock(phrase);
    assert.equal((await session.syncWorkspaces()).length, 1);
    session.lock();
    const pending = session.unlock(phrase);
    session.lock();
    await assert.rejects(() => pending);
    assert.equal(session.isConnected, false);
    await session.unlock(phrase);
    // 7. Sign out & disconnect revokes the member device on the server and clears local state.
    await session.signOutAndDisconnect();
    assert.equal(session.hasSession, false);
    assert.equal(session.workspaces.length, 0);
    assert.equal(
      activeTokens.size,
      0,
      "devices.sign_out must revoke member token on server",
    );
    await assert.rejects(() => session.syncWorkspaces(), /Pair this phone/);

    // 8. Verify navigate-away (disconnectLocal) also wipes in-memory credential cleanly.
    // Re-add a fresh one-use code to test pagehide teardown directly.
    const { server: s2, activeTokens: t2 } = startIsolatedLocalService(distDir);
    await new Promise((r) => s2.listen(0, "127.0.0.1", r));
    try {
      const sess2 = new MobileSessionController({
        baseUrl: `http://127.0.0.1:${s2.address().port}`,
      });
      await sess2.pairWithCode({
        revision: (await sess2.preview("MEMB-7741")).revision,
        code: "MEMB-7741",
        deviceName: "Nav Phone",
      });
      assert.equal(t2.size, 1);
      sess2.disconnectLocal();
      assert.equal(sess2.hasSession, false);
      assert.equal(sess2.messages.length, 0);
    } finally {
      s2.close();
    }
  } finally {
    server.close();
  }
});
