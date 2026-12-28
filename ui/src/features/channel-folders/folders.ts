import type { Me } from "@/contracts";

export const readFolders = "conversations.channel_folders";
export const reviewFolders = "conversations.review_channel_folders";
export const writeFolders = "conversations.set_channel_folders";
export const folderLimit = 8;

export function mayReviewFolders(operations: ReadonlyMap<string, unknown> | undefined, me?: Me) {
  return (
    operations?.has(readFolders) === true &&
    operations.has(reviewFolders) &&
    operations.has(writeFolders) &&
    me?.role === "owner" &&
    me.host_owner === true &&
    me.device_id == null
  );
}

export function pathProblem(path: string, paths: readonly string[]) {
  if (!/^(?:\/|[a-z]:[/\\]|\\\\[^\\]+\\[^\\]+)/i.test(path)) return "absolute";
  if (paths.includes(path)) return "duplicate";
  if (paths.length >= folderLimit) return "limit";
}

export function sameList(left: readonly string[], right: readonly string[]) {
  return left.length === right.length && left.every((value, index) => value === right[index]);
}

/** Make invisible characters visible in the review. The engine still receives the exact path. */
export function visiblePath(path: string) {
  return path.replace(
    // oxlint-disable-next-line no-control-regex
    /[\u0000-\u001f\u007f-\u009f\u061c\u200b-\u200f\u2028-\u202e\u2060-\u2069\ufeff]/g,
    (char) => `\\u${char.charCodeAt(0).toString(16).padStart(4, "0")}`,
  );
}
