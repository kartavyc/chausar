import type { World } from "./engine";
import { caller } from "./seed";

export async function pairMember(engine: World, workspace: string) {
  const { code } = (await engine.call("devices.pair_start", {
    role: "member",
    workspaces: [workspace],
  })) as { code: string };
  const response = await fetch(engine.url + "/api/pair", {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ code, name: "Fictional member's desktop" }),
  });
  const result = (await response.json()) as { ok?: { token: string } };
  if (!result.ok) throw new Error("Could not pair the fictional member");
  return { token: result.ok.token, call: caller(engine.url, result.ok.token) };
}
