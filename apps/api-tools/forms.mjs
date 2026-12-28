// multipart/form-data for reviewed OpenAPI writes. A file is its name, type and
// contents, all in the request the owner reads. Nothing here opens a path or a
// link. Refuse a value when the review could not show exactly what is sent.
import { randomBytes } from "node:crypto";

export const FORM = "multipart/form-data";
const FILE_CHARS = 100_000;
const MAX_PARTS = 100;

function check(ok, reason) {
  if (!ok) throw new Error(reason);
}

const mediaType = (s) =>
  /^(application|audio|font|image|model|text|video)\/[a-z0-9][a-z0-9.+-]{0,99}$/.test(s);

// An OpenAPI encoding can name several exact types. Wildcards and parameters
// would leave part of the outgoing header out of the review.
export function fileTypes(value) {
  if (value === undefined) return undefined;
  check(typeof value === "string", "Expected file types.");
  const types = [...new Set(value.split(",").map((s) => s.trim().toLowerCase()))];
  check(types.length <= 20 && types.every(mediaType), "Use exact file types.");
  return types;
}

export function fileSchema(types) {
  return {
    type: "object",
    description:
      "Give filename and media_type, then text for a readable file or base64 for any other. Never a path or a link.",
    properties: {
      filename: { type: "string", maxLength: 100 },
      media_type: { type: "string", maxLength: 128, ...(types && { enum: types }) },
      text: { type: "string", minLength: 1, maxLength: FILE_CHARS },
      base64: { type: "string", minLength: 1, maxLength: FILE_CHARS },
    },
    required: ["filename", "media_type"],
    additionalProperties: false,
  };
}

// Chausar's review replaces the value of a field with such a name by "not shown".
// Keep this at least as broad as secret_field in crates/kernel/src/shown.rs.
export function maskedName(name) {
  const words = name
    .replace(/([a-z0-9])([A-Z])/g, "$1_$2")
    .toLowerCase()
    .split("_")
    .filter(Boolean);
  return (
    words.some((w) =>
      /(password|passwd|secret|token|apikey|credentials?|passphrase|privatekey|authorization|cookie)$|^(otp|pin)$/.test(
        w,
      ),
    ) || /(^|_)(api|private|access|secret)_key(_|$)/.test(words.join("_"))
  );
}

// Joiners are part of written Hindi and emoji. Chausar marks them in the review.
const JOINERS = new Set(["\u200c", "\u200d", "\ufe0f"]);
function visible(text) {
  const odd = text.match(/[\p{Cc}\p{Cf}\p{Cs}\p{Zl}\p{Zp}\p{Default_Ignorable_Code_Point}]/gu) ?? [];
  return odd.every((ch) => ch === "\t" || ch === "\n" || JOINERS.has(ch));
}

function plain(value, listed = false) {
  if (Array.isArray(value)) {
    // The review joins a list with commas, and an empty list would send nothing.
    check(value.length > 0, "Leave out an empty list.");
    for (const v of value) plain(v, true);
  } else if (typeof value === "string") {
    check(visible(value), "Remove hidden characters.");
    check(!listed || (value && !/[,\n]/.test(value)), "Use list values without commas or line breaks.");
  } else if (Number.isInteger(value))
    // JSON.parse rounds larger numbers, so the review could show different digits.
    check(Number.isSafeInteger(value), "Number too large.");
}

function readable(bytes) {
  try {
    const text = new TextDecoder("utf-8", { fatal: true }).decode(bytes);
    return !(text.match(/\p{Cc}/gu) ?? []).some((ch) => !"\t\n\f\r".includes(ch));
  } catch {
    return false;
  }
}

function contents(file) {
  const { filename, media_type, text, base64 } = file;
  check(
    /^[\p{L}\p{N}][\p{L}\p{M}\p{N} ._()-]*$/u.test(filename) &&
      visible(filename) &&
      !/[ .]$|\.\.| {2}/.test(filename),
    "Use a plain file name without a folder.",
  );
  check(mediaType(media_type), "Use an exact file type.");
  check((text === undefined) !== (base64 === undefined), "Give the file as text or base64.");
  if (text !== undefined) {
    // The review lists these in the order given. Lines in the text must not be
    // able to stand in front of the real name and type.
    check(Object.keys(file).at(-1) === "text", "Give the file text last.");
    check(visible(text), "Remove hidden characters.");
    return Buffer.from(text);
  }
  const bytes = Buffer.from(base64, "base64");
  check(bytes.length && bytes.toString("base64") === base64, "Use standard base64.");
  check(!media_type.startsWith("text/") && !readable(bytes), "Give a readable file as text.");
  return bytes;
}

// `fields` maps each form field to whether it is a file, in the reviewed order.
export function encodeForm(fields, args) {
  for (const [name, value] of Object.entries(args)) if (!fields.get(name)) plain(value);
  const boundary = "chausar-" + randomBytes(24).toString("hex");
  const chunks = [];
  let parts = 0;
  const add = (name, header, bytes) => {
    check(++parts <= MAX_PARTS, "Too many form values.");
    chunks.push(
      Buffer.from(`--${boundary}\r\nContent-Disposition: form-data; name="${name}"${header}\r\n\r\n`),
      bytes,
      Buffer.from("\r\n"),
    );
  };
  for (const [name, file] of fields) {
    if (!Object.hasOwn(args, name)) continue;
    const value = args[name];
    if (file)
      add(name, `; filename="${value.filename}"\r\nContent-Type: ${value.media_type}`, contents(value));
    else for (const v of [value].flat()) add(name, "", Buffer.from(String(v)));
  }
  check(parts > 0, "Fill in at least one form field.");
  chunks.push(Buffer.from(`--${boundary}--\r\n`));
  return { body: Buffer.concat(chunks), type: `${FORM}; boundary=${boundary}` };
}
