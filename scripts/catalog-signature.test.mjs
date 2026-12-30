import assert from "node:assert/strict";
import { generateKeyPairSync } from "node:crypto";
import test from "node:test";
import {
  checkRelease,
  releaseBytes,
  signRelease,
} from "./catalog-signature.mjs";

function ephemeral() {
  return generateKeyPairSync("ed25519", {
    privateKeyEncoding: { type: "pkcs8", format: "pem" },
    publicKeyEncoding: { type: "spki", format: "pem" },
  });
}
test("a catalog release binds package bytes, locked skills and the selected signing identity", () => {
  const { privateKey, publicKey } = ephemeral();
  const other = ephemeral();
  const bytes = (manifest, lock) =>
    releaseBytes(Buffer.from(manifest), Buffer.from(lock));
  const expected = bytes("packages", "skills");
  const sig = signRelease(expected, privateKey, publicKey);
  checkRelease(expected, sig, publicKey);
  assert.throws(() => checkRelease(bytes("changed", "skills"), sig, publicKey));
  assert.throws(() =>
    checkRelease(bytes("packages", "changed"), sig, publicKey),
  );
  assert.throws(() => checkRelease(expected, sig, other.publicKey));
  assert.throws(() => signRelease(expected, privateKey, other.publicKey));
});
