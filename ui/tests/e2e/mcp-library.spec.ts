import { writeFile } from "node:fs/promises";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { expect, test, type Stage } from "./fixtures";
import { namedAccounts } from "./named-accounts";
import { pairMember } from "./pair-member";

const fixture = fileURLToPath(
  new URL("../../../crates/connect/tests/fixtures/mcp_server.py", import.meta.url),
);
const add = async (app: Stage, ws: string, arg?: string) => {
  const transport = {
    kind: "stdio",
    command: "/usr/bin/python3",
    args: arg ? [fixture, arg] : [fixture],
    env: arg ? { NOTES_TOKEN: "made-up-" + ws } : {},
  };
  return (await app.call("mcp.add", { name: "memos", transport }, ws)) as { id: string };
};

test("a member can retry a failed HTTP check without managing the account or starting a program", async ({
  fresh,
  page,
}) => {
  const { server, url, seen, revoked, calls } = await namedAccounts();
  try {
    const ws = await fresh.workspace("Warehouse");
    const base = (await fresh.call("mcp.add", { name: "Stock", transport: { kind: "http", url } }, ws)) as {
      id: string;
    };
    const account = (await fresh.call(
      "mcp.add_account",
      {
        id: base.id,
        label: "Cartons",
        token: "local-first",
      },
      ws,
    )) as { id: string };
    const local = await add(fresh, ws);
    await fresh.call("mcp.test", { id: account.id }, ws);
    const { token } = await pairMember(fresh, ws);
    await page.addInitScript(
      ([host, id]) => localStorage.setItem("chausar.workspace", JSON.stringify({ [host]: id })),
      [new URL(fresh.url).host, ws] as const,
    );
    await page.goto(fresh.url + "/#token=" + token);
    const open = (id: string) => page.goto(fresh.url + "/connections?panel=mcp:" + id);
    const panel = page.getByRole("complementary", { name: "Details" });
    const button = (name: string) => panel.getByRole("button", { name, exact: true });
    await open(local.id);
    await expect(panel.getByText("memos", { exact: true }).first()).toBeVisible();
    await expect(button("Check")).toHaveCount(0);
    await open(account.id);
    await expect(button("Check")).toBeEnabled();
    for (const label of ["Remove", "Sign in", "Sign out", "Add another account"])
      await expect(button(label)).toHaveCount(0);
    revoked.add("Bearer local-first");
    await button("Check").click();
    await expect(panel.getByRole("alert")).toContainText("ask the owner");
    await expect(panel).not.toContainText("local-first");
    revoked.clear();
    seen.length = 0;
    await button("Retry check").click();
    await expect(panel.getByText("lookup", { exact: true })).toBeVisible();
    await expect(panel.getByRole("alert")).toHaveCount(0);
    expect(new Set(seen)).toEqual(new Set(["Bearer local-first"]));
    expect(calls).toEqual([]);
  } finally {
    server.close();
    server.closeAllConnections();
  }
});

test("preview a local resource and a prompt without sharing either with a chat", async ({
  page,
  app,
}, info) => {
  const ws = await app.workspace("Memo studio");
  const { id } = await add(app, ws);
  await app.open(page, "/connections?panel=mcp:" + id, ws);
  const panel = page.getByRole("complementary", { name: "Details" });
  const check = panel.getByRole("button", { name: "Check", exact: true });
  const library = panel.getByRole("region", { name: "Server library" });
  await expect(check).toBeVisible();
  await expect(library).toHaveCount(0);
  await check.click();
  await library.getByRole("button", { name: "Resources" }).click();
  await library.getByRole("button", { name: "One" }).click();
  await expect(library.getByText("first memo")).toBeVisible();
  await library.getByRole("button", { name: "Prompts" }).click();
  await library.getByRole("button", { name: "greet" }).click();
  const preview = library.getByRole("button", { name: "Preview prompt" });
  await expect(preview).toBeDisabled();
  const field = library.getByRole("textbox", { name: "who" });
  await field.fill("Asha <img src=x>");
  await preview.click();
  await expect(library.getByText("Hello Asha <img src=x>")).toBeVisible();
  await expect(library.locator("img")).toHaveCount(0);
  await page.screenshot({ path: info.outputPath("mcp-preview.png") });
  await field.fill("Riya");
  await expect(library.getByText(/Hello Asha/)).toHaveCount(0);
  expect(await app.call("conversations.list", {}, ws)).toEqual([]);
  await expect(panel.getByRole("button", { name: "Show server output" })).toHaveCount(0);
  await panel.getByRole("switch", { name: "On" }).click();
  await expect(check).toBeDisabled();
  await expect(library).toHaveCount(0);
});

test("a failed local start notifies the owner and exposes only a diagnostic summary", async ({
  page,
  app,
}) => {
  const ws = await app.workspace("Failed server");
  const path = join(app.home, ws + ".py");
  await writeFile(
    path,
    "import sys\nsys.stdin.readline()\nprint('ModuleNotFoundError: private-module-name',file=sys.stderr,flush=True)\n",
  );
  const transport = { kind: "stdio", command: "/usr/bin/python3", args: [path], env: {} };
  const { id } = (await app.call("mcp.add", { name: "broken", transport }, ws)) as { id: string };
  await app.open(page, "/connections?panel=mcp:" + id, ws);
  const panel = page.getByRole("complementary", { name: "Details" });
  await panel.getByRole("button", { name: "Check", exact: true }).click();
  await expect(panel.getByRole("alert")).toContainText("before answering");
  await expect(page.getByText("broken could not start", { exact: true })).toBeVisible();
  await expect(page.getByRole("button", { name: "Review tool server" })).toBeVisible();
  // A reopened panel gets the next step from the saved failure, outside the original Check action.
  await app.open(page, "/connections?panel=mcp:" + id, ws);
  const failure = panel.getByRole("alert");
  await expect(failure).toContainText("before answering");
  await expect(failure).toContainText("using standard input and output");
  await expect(panel.getByRole("button", { name: "Retry check" })).toBeVisible();
  await expect(panel.getByRole("region", { name: "Server library" })).toHaveCount(0);
  await expect(panel).not.toContainText("missing dependency");
  await panel.getByRole("button", { name: "Show server output" }).click();
  await expect(panel.getByRole("list", { name: "Server output summary" })).toContainText(
    "missing dependency. Check its installation instructions.",
  );
  await expect(page.getByText(/private-module-name/)).toHaveCount(0);
  await panel.getByRole("button", { name: "Hide server output" }).click();
  await expect(panel).not.toContainText("missing dependency");
  await writeFile(
    path,
    "import runpy\nrunpy.run_path(" + JSON.stringify(fixture) + ", run_name='__main__')\n",
  );
  await panel.getByRole("button", { name: "Retry check", exact: true }).click();
  await expect(panel.getByRole("region", { name: "Server library" })).toBeVisible();
  await expect(panel.getByRole("alert")).toHaveCount(0);
  await expect(panel.getByRole("button", { name: "Show server output" })).toHaveCount(0);
});

test("failed and malformed library responses can be retried", async ({ page, app }) => {
  const ws = await app.workspace("Busy server");
  const { id } = await add(app, ws);
  await app.call("mcp.test", { id }, ws);
  let attempts = 0;
  await page.routeWebSocket(/.*/, (socket) => {
    const server = socket.connectToServer();
    socket.onMessage((msg) => {
      const f = JSON.parse(String(msg)) as { id: number; op: string };
      if (f.op === "mcp.resources") {
        attempts++;
        if (attempts === 1)
          return socket.send(
            JSON.stringify({ id: f.id, error: { code: "unavailable", message: "The test server is busy." } }),
          );
        if (attempts === 2)
          return socket.send(JSON.stringify({ id: f.id, ok: { result: [{ missing: "uri" }] } }));
      }
      server.send(msg);
    });
    server.onMessage((msg) => socket.send(msg));
  });
  await app.open(page, "/connections?panel=mcp:" + id, ws);
  const library = page.getByRole("region", { name: "Server library" });
  await expect(library).toBeVisible();
  expect(attempts).toBe(0);
  const browse = library.getByRole("button", { name: "Resources" });
  await browse.click();
  await expect(library.getByRole("alert")).toContainText("The test server is busy.");
  await library.getByRole("button", { name: "Try again" }).click();
  await expect(library.getByRole("alert")).toContainText("cannot read");
  await browse.click();
  await expect(library.getByRole("button", { name: "One" })).toBeVisible();
  await expect(library.getByRole("alert")).toHaveCount(0);
  expect(attempts).toBe(3);
});

test("sign-in checks the URL and cannot begin when the server is off", async ({ page, app }) => {
  const ws = await app.workspace("Remote server");
  const { id } = (await app.call(
    "mcp.add",
    { name: "remote", transport: { kind: "http", url: "http://127.0.0.1:57755/mcp" } },
    ws,
  )) as { id: string };
  await page.routeWebSocket(/.*/, (socket) => {
    const server = socket.connectToServer();
    socket.onMessage((msg) => {
      const f = JSON.parse(String(msg)) as { id: number; op: string };
      if (f.op === "mcp.sign_in")
        return socket.send(JSON.stringify({ id: f.id, ok: { open_url: "javascript:void(0)" } }));
      server.send(msg);
    });
    server.onMessage((msg) => socket.send(msg));
  });
  await app.open(page, "/connections?panel=mcp:" + id, ws);
  const panel = page.getByRole("complementary", { name: "Details" });
  const signIn = panel.getByRole("button", { name: "Sign in", exact: true });
  await signIn.click();
  await expect(panel.getByText("The server did not return a usable sign-in link.")).toBeVisible();
  expect(page.context().pages()).toHaveLength(1);
  await panel.getByRole("switch", { name: "On" }).click();
  await expect(signIn).toBeDisabled();
});

for (const give of [true, false]) {
  test(
    "owner can " + (give ? "allow" : "clear") + " saved keys before checking a changed local server",
    async ({ page, app }) => {
      const ws = await app.workspace("Changed server");
      await add(app, ws, "before");
      const { id } = await add(app, ws, "after");
      await app.open(page, "/connections?panel=mcp:" + id, ws);
      const panel = page.getByRole("complementary", { name: "Details" });
      const check = panel.getByRole("button", { name: "Check", exact: true });
      const sentence = panel.getByText(/NOTES_TOKEN/);
      await expect(sentence).toBeVisible();
      await expect(panel).not.toContainText("made-up-" + ws);
      await expect(check).toBeDisabled();
      await panel.getByRole("button", { name: give ? "Allow saved access" : "Clear saved access" }).click();
      if (!give) await page.getByRole("dialog").getByRole("button", { name: "Clear saved access" }).click();
      await expect(sentence).toHaveCount(0);
      await expect(check).toBeEnabled();
      await check.click();
      await expect(panel.getByRole("region", { name: "Server library" })).toBeVisible();
      const rows = (await app.call("mcp.list", {}, ws)) as { id: string; state: string; asking?: unknown }[];
      const row = rows.find((s) => s.id === id);
      expect(row?.state).toBe("ready");
      expect(row?.asking).toBeFalsy();
    },
  );
}
