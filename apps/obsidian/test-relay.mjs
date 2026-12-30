import assert from "node:assert/strict";
import https from "node:https";
import { createRequire } from "node:module";
import { mkdtempSync, readFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { execFileSync } from "node:child_process";
const { client, pairedClient, endpoint } = createRequire(import.meta.url)(
  "./client.js",
);
for (const invalid of [
  "http://host.invalid",
  "https://user@example.test",
  "https://example.test/pair",
  "https://example.test?x",
  "https://foo.test#code",
  "https://foo.test\\@evil.test",
  0,
  65536,
])
  assert.throws(() => client(invalid));
assert.equal(endpoint(4680).origin, "http://127.0.0.1:4680");
assert.throws(() => pairedClient("legacy", "https://example.test"));
const dir = mkdtempSync(join(tmpdir(), "chausar-obsidian-"));
const seen = [];
const oldAgent = https.globalAgent;
let server;
try {
  execFileSync(
    "openssl",
    [
      "req",
      "-newkey",
      "rsa:2048",
      "-x509",
      "-nodes",
      "-days",
      "1",
      "-subj",
      "/CN=localhost",
      "-addext",
      "subjectAltName=IP:127.0.0.1",
      "-keyout",
      "key.pem",
      "-out",
      "cert.pem",
    ],
    { cwd: dir, stdio: "pipe" },
  );
  const cert = readFileSync(join(dir, "cert.pem"));
  https.globalAgent = new https.Agent({ ca: cert });
  server = https.createServer(
    { key: readFileSync(join(dir, "key.pem")), cert },
    (req, res) => {
      let body = "";
      req.on("data", (chunk) => (body += chunk));
      req.on("end", () => {
        seen.push({
          url: req.url,
          auth: req.headers.authorization,
          workspace: req.headers["x-chausar-workspace"],
          body: JSON.parse(body),
        });
        if (req.url.endsWith("workspaces.list"))
          res.writeHead(307, { Location: "/redirected" });
        res.end(JSON.stringify({ ok: { accepted: true } }));
      });
    },
  );
  await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
  const address = "https://127.0.0.1:" + server.address().port;
  await client(address, "unused").pair(" private ");
  const api = pairedClient(
    JSON.stringify({ address, token: "private-device" }),
    1,
  );
  await api.send("ws", "chat", "Summarize", "Selected text");
  await assert.rejects(api.spaces());
  assert.equal(seen.length, 3);
  assert.equal(seen[0].auth, undefined);
  assert.equal(seen[0].body.code, "private");
  assert.equal(seen[1].auth, "Bearer private-device");
  assert.equal(seen[1].workspace, "ws");
  assert.match(seen[1].body.text, /Selected text/);
  assert.equal(seen[1].url, "/api/op/messages.send");
} finally {
  server?.close();
  https.globalAgent.destroy();
  https.globalAgent = oldAgent;
  rmSync(dir, { recursive: true, force: true });
}
