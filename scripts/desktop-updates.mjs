// Validate the public update channel before compiling. Never open the signing key or put
// signing material in a Tauri argument. Tauri signs the actual artifacts and verifies them.
import { readFileSync, readdirSync, statSync } from "node:fs";
import { isIP } from "node:net";
import { join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

function requireSetting(env, key) {
  const value = env[key]?.trim();
  if (!value) throw Error(`Set ${key} for signed releases.`);
  return value;
}

function secureUrl(address) {
  let url;
  try {
    url = new URL(address);
  } catch {
    throw Error("Use a public HTTPS address for releases.");
  }
  const host = url.hostname.replace(/\.$/, "");
  if (
    !address.startsWith("https://") ||
    !/^[a-z0-9-]+(\.[a-z0-9-]+)+$/i.test(host) ||
    url.protocol !== "https:" ||
    !host.includes(".") ||
    isIP(host) ||
    host.includes(":") ||
    /[\s?#{}\\]/.test(address) ||
    url.username ||
    url.password ||
    /\.(invalid|test|example|local|localhost)$/.test(host) ||
    /(^|\.)example\.(com|org|net)$/.test(host)
  ) {
    throw Error(
      "Use a public HTTPS address without credentials, query or fragment.",
    );
  }
  return address;
}

function decode(text) {
  const buffer = Buffer.from(text, "base64");
  if (buffer.toString("base64") !== text || !buffer.length)
    throw Error("Invalid release signing metadata.");
  return buffer;
}

function publicId(key) {
  const lines = decode(key).toString("utf8").trim().split(/\r?\n/);
  if (lines.length !== 2 || !lines[0].startsWith("untrusted comment: "))
    throw Error("Expected the release public key.");
  const raw = decode(lines[1]);
  if (raw.length !== 42 || raw.toString("ascii", 0, 2) !== "Ed")
    throw Error("Invalid release public key.");
  const id = raw.readBigUInt64LE(2);
  if (
    id === 0x64acdfb72a94bc13n ||
    id === 0n ||
    !raw.subarray(10).some(Boolean)
  )
    throw Error("Use a new release key, never a development key.");
  return id;
}

// Only the public key and endpoint reach the bundle. A normal local build has neither.
export function override(env, platform, version) {
  const tagged = env.GITHUB_REF_TYPE === "tag";
  if (!tagged && ["0", "", undefined].includes(env.UPDATER)) return null;
  if (env.UPDATER !== "1") throw Error("A tagged build requires UPDATER=1.");
  if (tagged && env.GITHUB_REF_NAME !== "v" + version)
    throw Error("The release tag must match the desktop version.");
  if (env.SKIP_ENGINE === "1")
    throw Error("Build the release engine from source.");
  const endpoint = secureUrl(requireSetting(env, "CHAUSAR_UPDATE_URL"));
  const key = requireSetting(env, "CHAUSAR_UPDATE_PUBLIC_KEY");
  publicId(key);
  requireSetting(env, "TAURI_SIGNING_PRIVATE_KEY");
  requireSetting(env, "TAURI_SIGNING_PRIVATE_KEY_PASSWORD");
  const bundle = { createUpdaterArtifacts: true };
  if (platform === "darwin") {
    const identity = requireSetting(env, "APPLE_SIGNING_IDENTITY");
    if (identity === "-" || identity.includes("Apple Development"))
      throw Error("Use a Developer ID Application identity for release.");
    for (const name of ["APPLE_TEAM_ID", "APPLE_ID", "APPLE_PASSWORD"])
      requireSetting(env, name);
    bundle.macOS = { signingIdentity: identity };
  }
  if (platform === "win32") {
    const certificateThumbprint = requireSetting(
      env,
      "WINDOWS_CERTIFICATE_THUMBPRINT",
    );
    if (!/^[0-9a-f]{40}$/i.test(certificateThumbprint))
      throw Error("Use the installed Windows signing certificate thumbprint.");
    bundle.windows = {
      certificateThumbprint,
      timestampUrl: secureUrl(requireSetting(env, "WINDOWS_TIMESTAMP_URL")),
    };
  }
  return {
    bundle,
    plugins: {
      updater: {
        endpoints: [endpoint],
        pubkey: key,
        requireSignedVersion: true,
        windows: { installMode: "passive" },
      },
    },
  };
}

// Check output completeness and version metadata. Cryptographic verification stays with
// the Tauri updater, which checks the entire signed artifact again before installing.
export function checkArtifacts(folder, since, key, version) {
  const expected = publicId(key);
  if (!Number.isSafeInteger(since) || since <= 0)
    throw Error("Missing release build time.");
  // Only top-level bundle outputs count. Ignore files inside expanded apps and installer staging trees.
  const outputs = readdirSync(folder, { recursive: true }).filter((name) =>
    /^(?:[^/\\]+[/\\])?[^/\\]+(?:\.app\.tar\.gz|\.appimage|\.deb|\.rpm|\.msi|\.exe)$/i.test(
      name,
    ),
  );
  if (!outputs.length) throw Error("No updater artifacts were produced.");
  for (const name of outputs) {
    const path = join(folder, name + ".sig");
    const signature = statSync(path, { throwIfNoEntry: false });
    if (!signature?.isFile() || signature.mtimeMs < since) {
      throw Error("Missing or stale signature for " + name);
    }
    const artifact = statSync(path.slice(0, -4));
    if (!artifact.isFile() || artifact.size === 0 || artifact.mtimeMs < since)
      throw Error("Missing update package.");
    const fields = decode(readFileSync(path, "utf8").trim())
      .toString("utf8")
      .trim()
      .split(/\r?\n/);
    const sig = decode(fields[1] ?? "");
    const trusted =
      fields[2]?.replace(/^trusted comment: /, "").split("\t") ?? [];
    if (
      fields.length !== 4 ||
      !fields[0].startsWith("untrusted comment: ") ||
      sig.toString("ascii", 0, 2) !== "ED" ||
      sig.length !== 74 ||
      sig.readBigUInt64LE(2) !== expected ||
      !fields[2]?.startsWith("trusted comment: ") ||
      trusted.filter((v) => v.startsWith("version:")).join() !==
        "version:" + version ||
      decode(fields[3] ?? "").length !== 64
    ) {
      throw Error(
        "The signed update must match the release key and app version.",
      );
    }
  }
}

if (
  process.argv[1] &&
  resolve(process.argv[1]) === fileURLToPath(import.meta.url)
) {
  try {
    const desktop = JSON.parse(
      readFileSync(
        new URL("../apps/desktop/src-tauri/tauri.conf.json", import.meta.url),
        "utf8",
      ),
    );
    if (desktop.plugins?.updater || desktop.bundle.createUpdaterArtifacts)
      throw Error("Configure the update channel only at release time.");
    const config = override(process.env, process.platform, desktop.version);
    if (process.argv[2] === "check") {
      if (!config) throw Error("Missing release configuration.");
      checkArtifacts(
        process.argv[3],
        Number(process.argv[4]),
        config.plugins.updater.pubkey,
        desktop.version,
      );
    } else if (config) {
      process.stdout.write(JSON.stringify(config));
    }
  } catch (error) {
    console.error(error.message);
    process.exitCode = 1;
  }
}
