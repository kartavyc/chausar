import { engineFetch } from "./network";

/** A one-use invitation is not an engine key. Keep it only in the open dialog. */
export type Ticket = { origin: string; code: string; local: boolean };
export function invitation(raw: string): Ticket | null {
  try {
    const value = raw.trim();
    const url = new URL(value);
    const local = ["localhost", "127.0.0.1", "[::1]"].includes(url.hostname);
    if (!local && url.protocol !== "https:") return null;
    if (!["https:", "http:"].includes(url.protocol) || ["[::]", "0.0.0.0"].includes(url.hostname))
      return null;
    const code = /^#code=([A-Za-z0-9]{4}-?[A-Za-z0-9]{4})$/.exec(url.hash)?.[1];
    // Exact grammar excludes credentials, unrelated fragments, queries,
    // aliases and strings that URL would silently normalize.
    if (!code || value !== url.origin + "/pair#code=" + code) return null;
    return { origin: url.origin, code, local };
  } catch {
    return null;
  }
}

export type Review = {
  role: "viewer" | "member" | "owner";
  name: string | null;
  every: boolean;
  rooms: { name: string; kind: "personal" | "business" }[];
  revision: string;
  expires_at: number;
};

async function post(ticket: Ticket, revision?: string) {
  const joining = !!revision;
  const res = await engineFetch(ticket.origin, joining ? "/api/pair" : "/api/pair/preview", {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    credentials: "omit",
    cache: "no-store",
    redirect: "error",
    referrerPolicy: "no-referrer",
    signal: AbortSignal.timeout(12000),
    body: JSON.stringify(
      joining ? { code: ticket.code, revision, name: "Chausar", platform: "desktop" } : { code: ticket.code },
    ),
  });
  if (res.status === 429) throw new Error("rate");
  if (res.status === 404) throw new Error("invalid");
  if (!res.ok) throw new Error("lost");
  return (await res.json()).ok;
}

export async function inspectInvitation(ticket: Ticket): Promise<Review> {
  const r = await post(ticket);
  if (
    !r ||
    !["member", "viewer", "owner"].includes(r.role) ||
    !(r.name === null || typeof r.name === "string") ||
    typeof r.revision !== "string" ||
    !/^[a-f0-9]{64}$/.test(r.revision) ||
    !Number.isSafeInteger(r.expires_at) ||
    typeof r.every !== "boolean" ||
    !Array.isArray(r.rooms) ||
    r.every !== !r.rooms.length ||
    (r.role === "owner" && !r.every) ||
    r.rooms.some(
      (room: Review["rooms"][number]) =>
        !room || typeof room.name !== "string" || !["personal", "business"].includes(room.kind),
    )
  )
    throw new Error("invalid");
  return r;
}

export async function joinInvitation(ticket: Ticket, review: Review): Promise<string> {
  const result = await post(ticket, review.revision);
  if (!result || result.role !== review.role || typeof result.token !== "string" || !result.token)
    throw new Error("lost");
  return result.token;
}
