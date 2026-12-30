// A session-only lock. No key, ciphertext, passphrase or token goes to Web Storage.
// Only the foreground page holds the unwrapped member credential.
async function derive(phrase, salt) {
  const bytes = new TextEncoder().encode(phrase);
  try {
    const secret = await crypto.subtle.importKey(
      "raw",
      bytes,
      "PBKDF2",
      false,
      ["deriveKey"],
    );
    return await crypto.subtle.deriveKey(
      { name: "PBKDF2", salt, iterations: 600000, hash: "SHA-256" },
      secret,
      { name: "AES-GCM", length: 256 },
      false,
      ["encrypt", "decrypt"],
    );
  } finally {
    bytes.fill(0);
  }
}
export async function wrap(token, phrase) {
  if (
    typeof phrase !== "string" ||
    phrase.trim().length < 12 ||
    phrase.length > 256
  )
    throw Error("Check passphrase length.");
  const salt = crypto.getRandomValues(new Uint8Array(16));
  const iv = crypto.getRandomValues(new Uint8Array(12));
  const key = await derive(phrase, salt);
  const clear = new TextEncoder().encode(token);
  try {
    return {
      salt,
      iv,
      box: await crypto.subtle.encrypt({ name: "AES-GCM", iv }, key, clear),
    };
  } finally {
    clear.fill(0);
  }
}
export async function unwrap({ salt, iv, box }, phrase) {
  const key = await derive(phrase, salt);
  const clear = new Uint8Array(
    await crypto.subtle.decrypt({ name: "AES-GCM", iv }, key, box),
  );
  try {
    return new TextDecoder().decode(clear);
  } finally {
    clear.fill(0);
  }
}
