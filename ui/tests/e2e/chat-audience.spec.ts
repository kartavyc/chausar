import type { Page } from "@playwright/test";
import { expect, test, type Stage } from "./fixtures";
import { caller } from "./seed";

const button = (page: Page, name: string) => page.getByRole("button", { name, exact: true });
const who = (page: Page) => page.getByRole("button", { name: "Who can read this chat?" });
const box = (page: Page) => page.getByRole("textbox", { name: /Message/ }).last();
const fixture = (name: string) => ({
  name,
  mimeType: "text/plain",
  buffer: Buffer.from("synthetic file " + name),
});

async function add(page: Page, ...names: string[]) {
  const picker = page.waitForEvent("filechooser");
  await button(page, "Attach files").click();
  await (await picker).setFiles(names.map(fixture));
}

async function join(app: Stage, name: string, workspaces: string[]) {
  const pair = (await app.call("devices.pair_start", { name, role: "member", workspaces })) as {
    code: string;
  };
  const response = await fetch(app.url + "/api/pair", {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ code: pair.code, name }),
  });
  const { ok } = await response.json();
  return { token: ok.token, call: caller(app.url, ok.token) };
}

test("a restricted member sees only permitted destinations and staged attachments stay with the original chat", async ({
  page,
  app,
}, info) => {
  const team = await app.workspace("Studio team");
  const personal = await app.workspace("Asha desk");
  const hidden = await app.workspace("Sunny notebook");
  const a = await join(app, "Asha", [team, personal]);
  await join(app, "Sunny", [team, hidden]);
  await page.goto(app.url + "/#token=" + a.token);
  await page.evaluate(
    ([host, id]) => localStorage.setItem("chausar.workspace", JSON.stringify({ [host]: id })),
    [new URL(app.url).host, team] as const,
  );
  await page.goto(app.url + "/chat/new");
  await expect(who(page)).toContainText("Shared workspace");
  let uploads = 0;
  page.on("request", (r) => {
    if (r.method() === "POST" && new URL(r.url()).pathname === "/files") uploads++;
  });
  await add(page, "the-plan.txt");
  await expect(button(page, "Save in Files")).toBeVisible();
  await box(page).fill("Draft for the team");
  await page.screenshot({ path: info.outputPath("staging.png") });
  await who(page).click();
  const switcher = page.getByRole("region", { name: "Switch workspace" });
  await expect(switcher).not.toContainText("Sunny");
  await expect(switcher).toContainText("You and the owner");
  await page.screenshot({ path: info.outputPath("access.png") });
  await switcher.getByRole("button", { name: "Asha desk" }).click();
  await expect(who(page)).toContainText("You and the owner");
  await expect(box(page)).toHaveValue("");
  await expect(page.getByText("the-plan.txt")).toHaveCount(0);
  await who(page).click();
  await expect(switcher).toContainText("One other device");
  await switcher.getByRole("button", { name: "Studio team" }).click();
  await expect(box(page)).toHaveValue("Draft for the team");
  await expect(button(page, "Remove the-plan.txt")).toBeVisible();
  expect(uploads).toBe(0);
  await expect(a.call("files.get", { path: "Attachments/the-plan.txt" }, team)).rejects.toThrow();
  await button(page, "Save in Files").click();
  await expect(page.getByText(/Saved attachments stay/)).toBeVisible();
  await expect(a.call("files.get", { path: "Attachments/the-plan.txt" }, team)).resolves.toMatchObject({
    workspace_id: team,
  });
  await expect(a.call("files.get", { path: "Attachments/the-plan.txt" }, personal)).rejects.toThrow();
  await page.reload();
  await expect(button(page, "Remove the-plan.txt")).toBeVisible();
  await expect(app.call("conversations.list", {}, team)).resolves.toEqual([]);
  await button(page, "Send").click();
  await expect(page.getByRole("article", { name: "You said" })).toContainText("the-plan.txt");
  expect(uploads).toBe(1);
});

test("an open invitation keeps picker, paste and drop local, with no file name or bytes in storage", async ({
  page,
  app,
}, info) => {
  const ws = await app.workspace("Personal until invited");
  const invite = (await app.call("devices.pair_start", { role: "viewer", workspaces: [ws] })) as {
    id: string;
  };
  await page.setViewportSize({ width: 390, height: 844 });
  await app.open(page, "/chat/new", ws);
  await expect(who(page)).toContainText("Open invitation");
  await who(page).click();
  await expect(page.getByRole("dialog")).toContainText("An unused invitation");
  await page.keyboard.press("Escape");
  let uploads = 0;
  page.on("request", (r) => {
    if (r.method() === "POST" && new URL(r.url()).pathname === "/files") uploads++;
  });
  await add(page, "secret1.txt");
  await box(page).evaluate((el) => {
    for (const kind of ["drop", "paste"]) {
      const data = new DataTransfer();
      data.items.add(new File(["synthetic file"], "secret-" + kind + ".txt", { type: "text/plain" }));
      const event =
        kind === "drop"
          ? new DragEvent(kind, { bubbles: true, dataTransfer: data })
          : new ClipboardEvent(kind, { bubbles: true, clipboardData: data });
      el.dispatchEvent(event);
    }
  });
  await expect(page.getByText("On device", { exact: true })).toHaveCount(3);
  const persisted = await page.evaluate(() => JSON.stringify(localStorage));
  expect(persisted).not.toMatch(/secret1\.txt|secret-drop|secret-paste|synthetic file/);
  await page.screenshot({ path: info.outputPath("mobile.png") });
  await button(page, "Remove secret-drop.txt").click();
  await app.call("devices.pair_cancel", { id: invite.id });
  await who(page).click();
  await page.keyboard.press("Escape");
  await expect(who(page)).toContainText("Owner devices only");
  await expect(page.getByText("On device", { exact: true })).toHaveCount(2);
  await box(page).fill("Do not send this without the files");
  await page.reload();
  await expect(page.getByText(/Remove the failed attachment/)).toBeVisible();
  await box(page).press("Control+Enter");
  await expect(box(page)).toHaveValue("Do not send this without the files");
  expect(uploads).toBe(0);
  await expect(app.call("conversations.list", {}, ws)).resolves.toEqual([]);
});

test("a new reader during an owner upload keeps the file local, and retry after partial Send uploads only the remaining file", async ({
  page,
  app,
}) => {
  const ws = await app.workspace("Open studio");
  await app.open(page, "/chat/new", ws);
  await expect(who(page)).toContainText("Owner devices only");
  let automatic = 0,
    first = 0,
    second = 0;
  await page.route("**/files?**", async (route) => {
    const url = new URL(route.request().url());
    if (url.searchParams.has("owner_draft")) {
      automatic++;
      await join(app, "Other reader", [ws]);
    } else if (url.searchParams.get("path")?.endsWith("second.txt")) {
      if (++second === 1) return route.abort();
    } else first++;
    return route.continue();
  });
  await add(page, "first.txt");
  await expect(button(page, "Save in Files")).toBeVisible();
  await expect(who(page)).toContainText("Shared workspace");
  await expect(app.call("files.get", { path: "Attachments/first.txt" }, ws)).rejects.toThrow();
  await add(page, "second.txt");
  await expect(page.getByText("On device", { exact: true })).toHaveCount(2);
  await box(page).fill("Review only when both are ready");
  await button(page, "Send").click();
  await expect(page.getByText(/Saved attachments stay/)).toBeVisible();
  await expect(box(page)).toHaveValue("Review only when both are ready");
  await expect(page.getByText("On device", { exact: true })).toHaveCount(1);
  await expect(app.call("conversations.list", {}, ws)).resolves.toEqual([]);
  await box(page).press("Enter");
  const sent = page.getByRole("article", { name: "You said" });
  await expect(sent).toContainText("first.txt");
  await expect(sent).toContainText("second.txt");
  expect([automatic, first, second]).toEqual([1, 1, 2]);
});

test("without a confirmed audience even the owner must choose when to share", async ({ page, app }) => {
  const ws = await app.workspace("Audience unavailable");
  let uploads = 0;
  page.on("request", (r) => {
    if (r.method() === "POST" && new URL(r.url()).pathname === "/files") uploads++;
  });
  await page.routeWebSocket(/.*/, (socket) => {
    const server = socket.connectToServer();
    socket.onMessage((message) => {
      const frame = JSON.parse(String(message));
      if (frame.op === "people.audiences") {
        socket.send(
          JSON.stringify({ id: frame.id, error: { code: "denied", message: "No access information" } }),
        );
        return;
      }
      server.send(message);
    });
  });
  await app.open(page, "/chat/new", ws);
  await expect(who(page)).toContainText("Access not confirmed");
  await add(page, "maybe.txt");
  await expect(button(page, "Save in Files")).toBeVisible();
  await button(page, "Remove maybe.txt").click();
  expect(uploads).toBe(0);
  await expect(app.call("files.get", { path: "Attachments/maybe.txt" }, ws)).rejects.toThrow();
});

test("desktop drops in shared chats use the local window only, and a blocked drop cannot become a text-only send", async ({
  page,
  app,
}) => {
  const ws = await app.workspace("Shared delivery");
  await join(app, "Observer", [ws]);
  // No native reads here. The shell has its own tests for window binding, size and access.
  await page.addInitScript(() => {
    const listeners = new Set<(e: { payload: string[] }) => void>();
    Object.assign(window, {
      __TAURI__: {
        event: {
          listen: async (name: string, fn: (e: { payload: string[] }) => void) => {
            if (name === "files-dropped") listeners.add(fn);
            return () => listeners.delete(fn);
          },
        },
        core: {
          invoke: async (name: string, args: { path: string }) => {
            if (name !== "take_chat_drop" || !args.path.endsWith("/notes.txt")) throw new Error("blocked");
            return new TextEncoder().encode("Invented notes").buffer;
          },
        },
      },
      __dropChat: (name: string) => listeners.forEach((f) => f({ payload: ["/local-only/" + name] })),
    });
  });
  let pathImports = 0,
    uploads = 0;
  page.on("websocket", (ws) =>
    ws.on("framesent", ({ payload }) => {
      if (payload.toString().includes("files.bring_in") || payload.toString().includes("/local-only/"))
        pathImports++;
    }),
  );
  page.on("request", (r) => {
    if (r.method() === "POST" && new URL(r.url()).pathname === "/files") uploads++;
  });
  await app.open(page, "/chat/new", ws);
  await expect(who(page)).toContainText("Shared workspace");
  const drop = async (file: string) =>
    page.evaluate(
      (file) => (window as unknown as { __dropChat: (name: string) => void }).__dropChat(file),
      file,
    );
  await drop("notes.txt");
  await expect(button(page, "Save in Files")).toBeVisible();
  await expect(button(page, "Remove notes.txt")).toBeVisible();
  expect(await page.evaluate(() => JSON.stringify(localStorage))).not.toContain("local-only");
  await drop("blocked.txt");
  await expect(page.getByText(/Remove the failed attachment/)).toBeVisible();
  await box(page).fill("Please summarize");
  await box(page).press("Enter");
  await expect(box(page)).toHaveValue("Please summarize");
  expect([uploads, pathImports]).toEqual([0, 0]);
  await button(page, "Remove Local attachment").click();
  await box(page).press("Enter");
  await expect(page.getByRole("article", { name: "You said" })).toContainText("notes.txt");
  expect([uploads, pathImports]).toEqual([1, 0]);
});
