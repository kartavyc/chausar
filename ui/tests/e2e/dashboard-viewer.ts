import type { Page } from "@playwright/test";
import type { Stage } from "./fixtures";
import { caller } from "./seed";

export async function viewer(app: Stage, page: Page, workspaces: string[], name: string) {
  const { code } = (await app.call("devices.pair_start", { name, role: "viewer", workspaces })) as {
    code: string;
  };
  const r = await fetch(app.url + "/api/pair", {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ code, name }),
  });
  const { ok } = (await r.json()) as { ok: { token: string } };
  await page.addInitScript(
    ([host, id]) => localStorage.setItem("chausar.workspace", JSON.stringify({ [host]: id })),
    [new URL(app.url).host, workspaces[0]!] as const,
  );
  await page.goto(app.url + "/#token=" + ok.token);
  return caller(app.url, ok.token);
}
