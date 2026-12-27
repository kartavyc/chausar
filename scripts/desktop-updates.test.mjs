import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import assert from "node:assert/strict";
import { override, checkArtifacts } from "./desktop-updates.mjs";

// Invented metadata for structural checks only. No keys are created or read here.
const encode = (s) => Buffer.from(s).toString("base64");
function field(type, length, id) {
  const bytes = Buffer.alloc(length, 15);
  bytes.write(type);
  bytes.writeBigUInt64LE(id, 2);
  return encode(bytes);
}
const publicKey = (id = 3n) =>
  encode("untrusted comment: fixture\n" + field("Ed", 42, id) + "\n");
const config = {
  UPDATER: "1",
  GITHUB_REF_TYPE: "tag",
  GITHUB_REF_NAME: "v1.2.3",
  CHAUSAR_UPDATE_URL: "https://release.service.dev/stable/latest.json",
  CHAUSAR_UPDATE_PUBLIC_KEY: publicKey(),
  TAURI_SIGNING_PRIVATE_KEY: "fake input",
  TAURI_SIGNING_PRIVATE_KEY_PASSWORD: "fake password",
};
const release = (extra = {}, target = "linux") =>
  override({ ...config, ...extra }, target, "1.2.3");

test("local builds never include an updater, release builds carry public details only", () => {
  assert.equal(override({}, "darwin", "1.2.3"), null);
  assert.equal(
    override(
      { ...config, GITHUB_REF_TYPE: "branch", UPDATER: "0" },
      "linux",
      "1.2.3",
    ),
    null,
  );
  const out = release();
  assert.deepEqual(out.plugins.updater.endpoints, [config.CHAUSAR_UPDATE_URL]);
  assert.equal(out.plugins.updater.pubkey, config.CHAUSAR_UPDATE_PUBLIC_KEY);
  assert.equal(out.plugins.updater.requireSignedVersion, true);
  assert.equal(out.bundle.createUpdaterArtifacts, true);
  assert.doesNotMatch(JSON.stringify(out), /fake/);
});

test("no tagged release can silently opt out or ship with a development channel", () => {
  for (const name of Object.keys(config).filter(
    (k) => k !== "GITHUB_REF_TYPE",
  )) {
    assert.throws(() => release({ [name]: " " }), name);
  }
  for (const feed of [
    "http://host.dev",
    "https://updates.example.invalid",
    "https://example.com",
    "https://127.0.0.1",
    "https://localhost",
    "https://secret@host.dev",
    "https://host.dev/?key=test",
    "https://host.dev/#frag",
    "https://host.dev/{foo}",
    "bad",
    "https:host.dev",
  ])
    assert.throws(() => release({ CHAUSAR_UPDATE_URL: feed }), feed);
  for (const key of [
    "arbitrary text",
    publicKey(0x64acdfb72a94bc13n),
    publicKey(0n),
  ])
    assert.throws(() => release({ CHAUSAR_UPDATE_PUBLIC_KEY: key }));
  assert.throws(() => release({ GITHUB_REF_NAME: "v1.0.0" }));
  assert.throws(() => release({ SKIP_ENGINE: "1" }));
});

test("release requires operating system signing information", () => {
  const mac = {
    APPLE_SIGNING_IDENTITY: "Developer ID Application: Fixture",
    APPLE_TEAM_ID: "fixture",
    APPLE_ID: "fixture",
    APPLE_PASSWORD: "fixture",
  };
  assert.throws(() => release({}, "darwin"));
  assert.throws(() =>
    release({ ...mac, APPLE_SIGNING_IDENTITY: "-" }, "darwin"),
  );
  assert.equal(
    release(mac, "darwin").bundle.macOS.signingIdentity,
    mac.APPLE_SIGNING_IDENTITY,
  );
  assert.throws(() => release({}, "win32"));
  const win = {
    WINDOWS_CERTIFICATE_THUMBPRINT: "f".repeat(40),
    WINDOWS_TIMESTAMP_URL: "https://stamp.service.dev",
  };
  assert.equal(
    release(win, "win32").bundle.windows.certificateThumbprint,
    win.WINDOWS_CERTIFICATE_THUMBPRINT,
  );
});

test("a release needs a fresh artifact and matching signing metadata", (t) => {
  const dir = mkdtempSync(join(tmpdir(), "chausar-release-test-"));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  const artifact = join(dir, "fixture.app.tar.gz");
  const check = () => checkArtifacts(dir, 1, publicKey(), "1.2.3");
  const fixture = (id, version) =>
    writeFileSync(
      artifact + ".sig",
      encode(
        [
          "untrusted comment: fixture",
          field("ED", 74, id),
          "trusted comment: timestamp:1\tfile:fixture\tversion:" + version,
          encode(Buffer.alloc(64, 2)),
        ].join("\n"),
      ),
    );
  assert.throws(check, /No updater/);
  writeFileSync(artifact, "fake");
  assert.throws(check, /Missing or stale/);
  fixture(3n, "1.2.3");
  check();
  assert.throws(
    () => checkArtifacts(dir, Date.now() + 5000, publicKey(), "1.2.3"),
    /stale signature/,
  );
  fixture(4n, "1.2.3");
  assert.throws(check, /match/);
  fixture(3n, "1.2.1");
  assert.throws(check, /match/);
  fixture(3n, "1.2.1\tversion:1.2.3");
  assert.throws(check, /match/);
});
