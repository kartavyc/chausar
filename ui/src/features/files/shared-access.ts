import type { SharedFolder, SharedFolderAccess, SharedFolderReview } from "@/contracts";

export function foldersFor(review: SharedFolderReview | undefined, ws: string, agent: string) {
  if (review?.workspace_id !== ws || !review.agents.some((a) => a.id === agent && a.active)) return [];
  return review.folders.filter((f) => Object.hasOwn(f.grants, agent));
}

export function selectAccess(
  grants: SharedFolder["grants"],
  id: string,
  access: SharedFolderAccess | "none",
) {
  const next = { ...grants };
  if (access === "none") delete next[id];
  else next[id] = access;
  return next;
}

export function memberName(review: SharedFolderReview, id: string) {
  const a = review.agents.find((a) => a.id === id);
  if (!a) return id;
  return review.agents.some((other) => other.id !== id && other.name === a.name)
    ? a.name + " · " + id.slice(-8)
    : a.name;
}

// Include removals and unchanged grants in the final review, even when the
// agent has since left the business. Never identify an agent by name alone.
export function accessRows(
  review: SharedFolderReview,
  grants: SharedFolder["grants"],
  before: SharedFolder["grants"] = {},
) {
  const ids = new Set([...Object.keys(grants), ...Object.keys(before)]);
  return [...ids].map((id) => {
    const a = review.agents.find((a) => a.id === id);
    return { id, name: memberName(review, id), active: !!a?.active, before: before[id], access: grants[id] };
  });
}
