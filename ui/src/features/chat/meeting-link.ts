// A suggestion only. Keep the complete invitation for review and let meetings.review
// validate it. Do not extract a nested URL from a redirect, credentials or a fragment.
export function googleMeetLink(text: string): string | undefined {
  const links = new Set<string>();
  for (const match of text.matchAll(/(?:^|[\s(<["“])(https:\/\/meet\.google\.com\/[^\s<>"”\]]+)/gu)) {
    if (match[1]!.length > 4100) continue;
    const link = match[1]!.replace(/[).,!?;:।]+$/u, "");
    if (
      link.length > 4096 ||
      !/^https:\/\/meet\.google\.com\/[a-z]{3}-[a-z]{4}-[a-z]{3}\/?(?:\?[^#\\()\p{C}]+)?$/u.test(link)
    )
      continue;
    links.add(link);
    if (links.size > 1) return undefined;
  }
  return links.values().next().value;
}

// Match the room hash from connect/meetings/link.rs. This is for display only.
// Consent, account binding and the right to request another visit stay in the engine.
export async function meetRoom(workspace: string, link: string) {
  const code = new URL(link).pathname.split("/")[1];
  const data = new TextEncoder().encode(JSON.stringify([workspace, "Google Meet", code]));
  const digest = await crypto.subtle.digest("SHA-256", data);
  return Array.from(new Uint8Array(digest), (v) => v.toString(16).padStart(2, "0")).join("");
}
