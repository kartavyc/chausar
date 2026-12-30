// Detached signatures for the whole reviewed, locked catalog. The verification
// key is supplied independently by the release owner, never by the catalog.
import { createPrivateKey, createPublicKey, sign, verify } from "node:crypto";
import { readFileSync, writeFileSync } from "node:fs";
import { execFileSync } from "node:child_process";
import { resolve } from "node:path";
import { fileURLToPath } from "node:url";

export function releaseBytes(manifest, lock) {
  return Buffer.concat([
    Buffer.from("chausar/catalog/v1\0"),
    manifest,
    Buffer.from([0]),
    lock,
  ]);
}
export function checkRelease(bytes, detached, publicKey) {
  const key = createPublicKey(publicKey);
  if (
    key.asymmetricKeyType !== "ed25519" ||
    !verify(null, bytes, key, detached)
  ) {
    throw Error("Catalog signature did not verify.");
  }
}
export function signRelease(bytes, secret, publicKey) {
  const key = createPrivateKey(secret);
  if (key.asymmetricKeyType !== "ed25519")
    throw Error("Expected an Ed25519 release key.");
  const detached = sign(null, bytes, key);
  checkRelease(bytes, detached, publicKey);
  return detached;
}

if (resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  const [mode, destination] = process.argv.slice(2);
  if (
    !["sign", "verify"].includes(mode) ||
    !destination ||
    !process.env.CATALOG_PUBLIC_KEY
  ) {
    throw Error(
      "Set CATALOG_PUBLIC_KEY and choose sign or verify followed by a detached signature path.",
    );
  }
  const cwd = fileURLToPath(new URL("../", import.meta.url));
  const read = (name) => readFileSync(resolve(cwd, "ledger", name));
  const bytes = releaseBytes(
    read("catalog-manifest.json"),
    read("skills-lock.json"),
  );
  execFileSync("python3", ["scripts/build_catalog_lock.py", "--check"], {
    cwd,
    env: { PATH: process.env.PATH },
    stdio: "inherit",
  });
  if (mode === "verify") {
    checkRelease(
      bytes,
      readFileSync(destination),
      process.env.CATALOG_PUBLIC_KEY,
    );
  } else {
    const sig = signRelease(
      bytes,
      process.env.CATALOG_SIGNING_KEY,
      process.env.CATALOG_PUBLIC_KEY,
    );
    writeFileSync(destination, sig, { flag: "wx" });
  }
}
