/** A signed URL is never a durable credential. In an old message it is only a
 * reference to an immutable library item, to be opened afresh by this reader. */
export function linkedAsset(path: string, workspace: string) {
  const match = /^\/files\/(ast_[\w-]{1,96})\?([^#\s\\]+)$/.exec(path);
  if (!match) return;
  const params = new URLSearchParams(match[2]);
  const required = ["ws", "v", "link", "exp", "sig"];
  if (
    required.some((name) => params.getAll(name).length !== 1 || !params.get(name)) ||
    params.get("ws") !== workspace ||
    params.get("v") !== "1" ||
    (params.has("download") && params.get("download") !== "1") ||
    params.size !== required.length + Number(params.has("download"))
  )
    return;
  return match[1];
}
