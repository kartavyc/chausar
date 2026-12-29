import type { HookFilter } from "@/contracts";

const bytes = (s: string) => new TextEncoder().encode(s).length;

export function filterNumber(text: string) {
  if (!/^-?(?:0|[1-9]\d*)(?:\.\d+)?(?:[eE][+-]?\d+)?$/.test(text)) return;
  const n = Number(text);
  if (Math.abs(n) <= Number.MAX_SAFE_INTEGER) return n;
}

function keys(path: string) {
  if (bytes(path) > 256) return;
  if (!path.startsWith("/")) {
    if (/^[a-zA-Z0-9_-]+(\.[a-zA-Z0-9_-]+)*$/.test(path)) return path.split(".");
    return;
  }
  if (/~(?![01])|\p{Cc}/u.test(path)) return;
  return path
    .slice(1)
    .split("/")
    .map((s) => s.replaceAll("~1", "/").replaceAll("~0", "~"));
}

// Keep arbitrary field names as data. Even "__proto__" is an ordinary key here.
type Fields = Record<string, unknown>;
const fields = (): Fields => Object.create(null);

export function hookExample(rules: HookFilter[]) {
  if (rules.length > 16) return "";
  const root = fields();
  const objects = new Set<Fields>();
  for (const { path, equals } of rules) {
    const parts = keys(path);
    if (
      !parts ||
      (typeof equals === "string" && (!equals.trim() || bytes(equals) > 512)) ||
      (typeof equals === "number" && !(Math.abs(equals) <= Number.MAX_SAFE_INTEGER))
    )
      return "";
    const last = parts.pop()!;
    let at = root;
    const dotted = !path.startsWith("/");
    for (const key of parts) {
      if (dotted) objects.add(at);
      if (!(key in at)) at[key] = fields();
      const child = at[key];
      if (child === null || typeof child !== "object") return "";
      at = child as Fields;
    }
    if (last in at) return "";
    if (dotted) objects.add(at);
    at[last] = equals;
  }

  // Only show arrays for consecutive pointer indices. A numeric object key can be arbitrarily large.
  function arrayLike(value: Fields) {
    const names = Object.keys(value);
    return !objects.has(value) && names.length && names.every((name, i) => name === String(i));
  }
  if (!arrayLike(root)) {
    if (!("type" in root)) root.type = "order.created";
    if (!("data" in root)) root.data = { id: "example-1" };
  }
  return JSON.stringify(
    root,
    (_, value) => {
      if (value && typeof value === "object" && !Array.isArray(value) && arrayLike(value))
        return Object.values(value);
      return value;
    },
    2,
  );
}
