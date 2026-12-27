// When the start, the shell, or the engine's answers break, the window says so in plain words and
// gives a way on. It is never left empty.
import { expect, test } from "./fixtures";

test("a start that breaks says so, with the details and a way to try again", async ({ page, app }) => {
  // The colour scheme is read while starting; here the browser refuses it.
  await page.addInitScript(() => {
    const real = window.matchMedia.bind(window);
    window.matchMedia = (q: string) => {
      if (q.includes("prefers-color-scheme")) throw new Error("matchMedia is not available");
      return real(q);
    };
  });
  await app.open(page);
  await expect(page.getByRole("heading", { name: "Chausar could not open this window" })).toBeVisible();
  await expect(page.getByRole("button", { name: "Try again" })).toBeVisible();
  await expect(page.getByRole("button", { name: "Copy the details" })).toBeVisible();
  await page.getByText("Details", { exact: true }).click();
  await expect(page.getByText("matchMedia is not available")).toBeVisible();
});

test("a shell that throws while drawing says so in Hindi when that is the language", async ({
  page,
  app,
}) => {
  await page.addInitScript(() => {
    localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi" }));
    const real = window.matchMedia.bind(window);
    window.matchMedia = (q: string) => {
      const m = real(q);
      if (!q.includes("48rem")) return m;
      // Fine while loading, broken once the shell draws.
      return new Proxy(m, {
        get: (t, k) => {
          if (k === "matches") throw new Error("the narrow check broke");
          const v = Reflect.get(t, k) as unknown;
          return typeof v === "function" ? (v as (...a: unknown[]) => unknown).bind(t) : v;
        },
      });
    };
  });
  await app.open(page);
  await expect(page.getByRole("heading", { name: "Chausar यह विंडो नहीं खोल सका" })).toBeVisible();
  await expect(page.locator("html")).not.toHaveText(/^\s*$/);
  await page.getByText("विवरण", { exact: true }).click();
  await expect(page.getByText("the narrow check broke").first()).toBeVisible();
});

test("an engine without an operation the shell needs leaves words, not an empty window", async ({
  page,
  app,
}) => {
  // The engine answers that it has no such operation, as an older engine would.
  await page.routeWebSocket(/.*/, (ws) => {
    const server = ws.connectToServer();
    ws.onMessage((m) => {
      const f = JSON.parse(String(m)) as { id?: number; op?: string };
      if (f.op === "workspaces.list")
        ws.send(
          JSON.stringify({
            id: f.id,
            error: { code: "not_found", message: "There is no operation workspaces.list.", recovery: null },
          }),
        );
      else server.send(m);
    });
    server.onMessage((m) => ws.send(m));
  });
  await app.open(page);
  await expect(page.getByText("There is no operation workspaces.list.")).toBeVisible({ timeout: 15_000 });
  await expect(page.getByText("Try again. If it keeps happening, restart Chausar.")).toBeVisible();
  await expect(page.getByRole("button", { name: "Try again" })).toBeVisible();
});
