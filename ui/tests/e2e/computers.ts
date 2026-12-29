import { readFileSync } from "node:fs";
import { join } from "node:path";
import type { Page } from "@playwright/test";
import { KEYS, type Stage } from "./fixtures";

export async function computers(
  page: Page,
  local: Stage,
  remote: Stage,
  role: "member" | "viewer",
  more: Awaited<ReturnType<typeof linkComputer>>[] = [],
) {
  const here = await local.workspace("Design room");
  await remote.call("providers.connect", { id: "openai", key: KEYS.good });
  const there = await remote.workspace("Design room");
  const hidden = await remote.workspace("Other work");
  const settings = { name: "Studio", role: "Reviews work", instructions: "Review the brief." };
  const remoteAgent = (await remote.call("agents.create", settings, there)) as { id: string };
  await remote.call("agents.create", { ...settings, name: "Private assistant" }, hidden);
  await local.call("agents.create", settings, here);
  const link = await linkComputer(remote, there, role);
  await desktopComputers(page, local, here, [link, ...more]);
  return { host: link.id, here, there, remoteAgent, link };
}

export async function linkComputer(remote: Stage, workspace: string, role: "member" | "viewer") {
  const { code } = (await remote.call("devices.pair_start", {
    name: "Desk",
    role,
    workspaces: [workspace],
  })) as {
    code: string;
  };
  const response = await fetch(remote.url + "/api/pair", {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ code, name: "Desk" }),
  });
  const { ok } = await response.json();
  const host = new URL(remote.url).host;
  return { id: host, name: "This computer", url: remote.url, token: ok.token as string };
}

export async function desktopComputers(
  page: Page,
  local: Pick<Stage, "url" | "token">,
  here: string,
  saved: { id: string; name: string; url: string; token: string }[],
) {
  const root = new URL("../../../", import.meta.url).pathname;
  const ui = process.env.CHAUSAR_UI ?? join(root, "ui/dist");
  const config = JSON.parse(readFileSync(join(root, "apps/desktop/src-tauri/tauri.conf.json"), "utf8"));
  await page.context().route("http://tauri.localhost/**", async (route) => {
    const path = new URL(route.request().url()).pathname;
    await route.fulfill({
      path: join(ui, /\.\w+$/.test(path) ? path : "index.html"),
      headers: { "content-security-policy": config.app.security.csp },
    });
  });
  await page.context().grantPermissions(["local-network-access"], { origin: "http://tauri.localhost" });
  await page.context().addInitScript(
    ({ a, ws }) => {
      if (location.origin !== "http://tauri.localhost") return;
      Object.assign(window, { __CHAUSAR__: a });
      sessionStorage.setItem("chausar.window-workspace." + new URL(a.url).host, ws);
    },
    {
      a: { url: local.url, token: local.token, platform: "desktop" },
      ws: here,
    },
  );
  // Only the first page gets the pairing. Reopened windows must find the saved computer.
  await page.addInitScript((servers) => {
    if (location.origin === "http://tauri.localhost" && !localStorage.getItem("chausar.servers"))
      localStorage.setItem("chausar.servers", JSON.stringify({ servers, current: null }));
  }, saved);
}
