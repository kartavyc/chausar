import { createServer } from "node:http";
import type { AddressInfo } from "node:net";
import { KEYS, expect, test, sendFromHome } from "./fixtures";
import { caller } from "./seed";

test("only the owner can open browser sessions from a direct link or a side panel", async ({
  app,
  page,
  browser,
}) => {
  const ws = await app.workspace("Paper shop");
  await app.open(page, "/browser", ws);
  await expect(page.getByRole("button", { name: "New tab", exact: true })).toBeVisible();
  await expect(page.getByText(/Anyone in this workspace can see downloads/)).toBeVisible();
  for (const role of ["viewer", "member"]) {
    const { code } = (await app.call("devices.pair_start", { role, workspaces: [ws] })) as { code: string };
    const response = await fetch(app.url + "/api/pair", {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ code }),
    });
    const { ok } = (await response.json()) as { ok: { token: string; role: string } };
    expect(ok.role).toBe(role);
    const tab = await browser.newPage();
    try {
      const calls: string[] = [];
      const check = (text: string) => {
        const name = text.match(/browser\.[a-z_]+/)?.[0];
        if (name) calls.push(name);
      };
      tab.on("websocket", (socket) => socket.on("framesent", ({ payload }) => check(String(payload))));
      tab.on("request", (r) => {
        if (r.url().includes("/api/op/")) check(r.url());
      });
      await tab.goto(app.url + "/#token=" + ok.token);
      await expect(tab.getByRole("link", { name: "Settings", exact: true })).toBeVisible();
      for (const path of ["/browser?tab=tab_shop", "/?panel=browser-tab:tab_shop"]) {
        await tab.goto(app.url + path);
        await expect(tab.getByText("Only the owner can view browser sessions")).toBeVisible();
        await expect(tab.getByRole("button", { name: "New tab", exact: true })).toHaveCount(0);
        await tab.getByRole("button", { name: "Open Files", exact: true }).click();
        await expect(tab).toHaveURL(/\/files$/);
      }
      await tab.goto(app.url + "/settings/browser");
      await expect(tab.getByRole("link", { name: "Settings", exact: true })).toBeVisible();
      await expect(tab.getByRole("link", { name: "Browser profiles" })).toHaveCount(0);
      await expect(tab.getByRole("button", { name: "New profile" })).toHaveCount(0);
      expect(calls).toEqual([]);
    } finally {
      await tab.close();
    }
  }
});

test("a private approval picture is temporary and the owner can still decline after restart", async ({
  fresh,
  page,
}) => {
  test.setTimeout(75_000);
  let sent = 0;
  const site = createServer((req, res) => {
    if (req.method === "POST") sent++;
    res.setHeader("content-type", "text/html; charset=utf-8");
    res.end(
      '<!doctype html><title>Tea order</title><form method="post"><button>Send message</button></form>',
    );
  });
  await new Promise<void>((resolve) => site.listen(0, "127.0.0.1", resolve));
  const ws = await fresh.workspace("Test shop");
  try {
    await fresh.call("providers.connect", { id: "openai", key: KEYS.good });
    const url = `http://127.0.0.1:${(site.address() as AddressInfo).port}/`;
    const { id } = (await fresh.call("browser.open", { url }, ws)) as { id: string };
    const request = "Check the tea order";
    fresh.ai.turns.push({
      when: request,
      steps: [
        () => ({
          tool: {
            name: "browser.click",
            input: { tab: id, target: { role: "button", name: "Send message" } },
          },
        }),
      ],
    });
    await fresh.open(page, "/", ws);
    await sendFromHome(page, request);
    const preview = page.getByRole("button", { name: "Open the picture of the page" });
    await expect(preview).toBeVisible({ timeout: 14_000 });
    await preview.click();
    const dialog = page.getByRole("dialog", { name: /Private preview until/ });
    await expect(dialog).toBeVisible();
    await expect
      .poll(() => dialog.getByRole("img").evaluate((img) => (img as HTMLImageElement).naturalWidth))
      .toBeGreaterThan(0);
    await page.keyboard.press("Escape");
    await expect(dialog).toHaveCount(0);
    const files = await fresh.call("files.list", {}, ws);
    expect(JSON.stringify(files)).not.toContain("Browser approvals");
    await fresh.call("browser.stop", {}, ws);
    fresh.kill();
    await fresh.restart();
    await page.goto(fresh.url + "/approvals");
    await expect(page.getByText(/The private preview is unavailable/)).toBeVisible();
    await expect(preview).toHaveCount(0);
    await page.getByRole("button", { name: "Check the current tab" }).click();
    await expect(page.getByRole("img", { name: /^Live view of/ })).toBeVisible({ timeout: 15_000 });
    await page.goto(fresh.url + "/approvals");
    await page.getByRole("button", { name: "No", exact: true }).click();
    await expect.poll(async () => fresh.call("approvals.list", { state: "pending" }, ws)).toEqual([]);
    expect(sent).toBe(0);
  } finally {
    await fresh.call("browser.stop", {}, ws).catch(() => {});
    site.close();
  }
});

test("a still page recovers a lost first frame, offers retry and stops watching on exit", async ({
  fresh,
  page,
}, info) => {
  const site = createServer((_req, res) => {
    res.setHeader("content-type", "text/html; charset=utf-8");
    res.end("<!doctype html><title>Check delivery</title><h1>Delivery notes</h1>");
  });
  await new Promise<void>((resolve) => site.listen(0, "127.0.0.1", resolve));
  const ws = await fresh.workspace("Test deliveries");
  await fresh.call("providers.connect", { id: "openai", key: KEYS.good });
  let starts = 0,
    stops = 0,
    dropped = 0;
  try {
    const { id } = (await fresh.call(
      "browser.open",
      { url: "http://127.0.0.1:" + (site.address() as AddressInfo).port },
      ws,
    )) as { id: string };
    await page.routeWebSocket("**/rpc", (socket) => {
      const server = socket.connectToServer();
      socket.onMessage((raw) => {
        const f = JSON.parse(String(raw));
        if (f.op === "browser.watch" && f.input.tab === id && f.input.after === undefined) {
          if (f.input.on) starts++;
          else stops++;
        }
        server.send(raw);
      });
      server.onMessage((raw) => {
        const f = JSON.parse(String(raw));
        if (f.ok?.frame && starts < 3) {
          dropped++;
          delete f.ok.frame;
          socket.send(JSON.stringify(f));
          return;
        }
        if (f.signal?.channel === id && f.signal?.kind === "frame" && starts < 3) {
          dropped++;
          return;
        }
        socket.send(raw);
      });
    });
    await fresh.open(page, "/browser?tab=" + id, ws);
    await expect(page.getByText("The live view didn’t start.")).toBeVisible({ timeout: 15000 });
    expect(starts).toBe(2);
    await expect.poll(() => stops).toBe(2);
    expect(dropped).toBeGreaterThan(0);
    await page.getByRole("button", { name: "Try again", exact: true }).click();
    await expect(page.getByRole("img", { name: /^Live view of/ })).toBeVisible({ timeout: 10000 });
    await page.screenshot({ path: info.outputPath("recovered.png") });
    await page.getByRole("link", { name: "Home", exact: true }).click();
    await expect.poll(() => stops).toBe(starts);
  } finally {
    await fresh.call("browser.stop", {}, ws).catch(() => {});
    site.close();
  }
});

test("owner starts private entry, submits on the private page and hands back a blank tab without leaking markers", async ({
  app,
  page,
}) => {
  test.setTimeout(75_000);
  const marker = "priv4821";
  const sensitive = new RegExp(`${marker}|private-submitted|Private confirmation|Private receipt`);
  const visits: string[] = [];
  const site = createServer((req, res) => {
    const path = req.url ?? "/";
    visits.push(path);
    res.setHeader("content-type", "text/html; charset=utf-8");
    if (path.startsWith("/private-submitted")) {
      res.end(
        `<!doctype html><title>Private receipt ${marker}</title>` +
          `<body style="margin:0;padding:24px;font:24px system-ui">` +
          `<h1>Private confirmation ${marker}</h1>` +
          `<p>Submitted ${marker}</p></body>`,
      );
      return;
    }
    res.end(
      '<!doctype html><title>Public desk</title><body style="margin:0">' +
        '<form action="/private-submitted" method="get">' +
        '<input name="marker" autofocus style="position:absolute;inset:0;width:95%;height:50%;font:24px system-ui">' +
        "</form></body>",
    );
  });
  await new Promise<void>((resolve) => site.listen(0, "127.0.0.1", resolve));
  const origin = `http://127.0.0.1:${(site.address() as AddressInfo).port}`;
  const publicUrl = `${origin}/public-desk`;
  const ws = await app.workspace("Private entry desk");

  const inputCalls = new Set<number>();
  let inputAcks = 0;
  let lastPrivateDoc = "";
  let inPrivate = false;
  const privateSignals: string[] = [];
  const leakedPayloads: string[] = [];

  try {
    const { id } = (await app.call("browser.open", { url: publicUrl }, ws)) as { id: string };
    page.on("websocket", (socket) => {
      socket.on("framesent", ({ payload }) => {
        try {
          const msg = JSON.parse(String(payload)) as { id?: number; op?: string };
          if (msg.op === "browser.input" && typeof msg.id === "number") inputCalls.add(msg.id);
        } catch {}
      });
      socket.on("framereceived", ({ payload }) => {
        const text = String(payload);
        if (sensitive.test(text)) leakedPayloads.push(text);
        try {
          const msg = JSON.parse(text) as {
            id?: number;
            ok?: { private_frame?: { document?: string } | null };
            error?: unknown;
            signal?: { channel?: string; kind?: string };
          };
          if (typeof msg.id === "number" && inputCalls.has(msg.id) && !msg.error) {
            inputCalls.delete(msg.id);
            inputAcks++;
          }
          const doc = msg.ok?.private_frame?.document;
          if (typeof doc === "string" && doc) lastPrivateDoc = doc;
          if (
            inPrivate &&
            msg.signal?.channel === id &&
            ["frame", "navigated", "dialog", "popup"].includes(msg.signal.kind ?? "")
          ) {
            privateSignals.push(msg.signal.kind ?? "");
          }
        } catch {}
      });
    });

    await app.open(page, `/browser?tab=${id}`, ws);
    await expect(page.getByRole("img", { name: /^Live view of/ })).toBeVisible({ timeout: 20_000 });
    await expect(page.getByLabel("Address", { exact: true })).toHaveValue(publicUrl);

    const startPrivate = page.getByRole("button", { name: "Start private entry", exact: true });
    await expect(startPrivate).toBeVisible();
    await startPrivate.click();

    await expect(
      page.getByText(
        "Only the owner on this computer can see the live page. Page inspection, recording and shared pictures are paused.",
      ),
    ).toBeVisible();
    await expect(
      page.getByText("Handing back closes this page and returns a blank tab to the agent."),
    ).toBeVisible();
    await expect(page.getByText(origin, { exact: true })).toBeVisible({ timeout: 15_000 });
    await expect(page.getByLabel("Address", { exact: true })).toHaveCount(0);
    const privateImage = page.getByRole("img", { name: "Live view of Private entry", exact: true });
    await expect(privateImage).toBeVisible({ timeout: 15_000 });
    await expect
      .poll(() => privateImage.evaluate((el) => (el as HTMLImageElement).naturalWidth))
      .toBeGreaterThan(0);
    await expect(app.call("browser.snapshot", { tab: id }, ws)).rejects.toThrow(/owner has this tab/i);

    lastPrivateDoc = "";
    await page.getByRole("button", { name: "Take over", exact: true }).click();
    const handBack = page.getByRole("button", { name: "Clear page and hand back", exact: true });
    await expect(handBack).toBeVisible({ timeout: 15_000 });
    await expect(privateImage).toBeVisible({ timeout: 15_000 });
    await expect
      .poll(() => privateImage.evaluate((el) => (el as HTMLImageElement).naturalWidth))
      .toBeGreaterThan(0);
    await expect.poll(() => Boolean(lastPrivateDoc)).toBe(true);

    inPrivate = true;
    const box = (await privateImage.boundingBox())!;
    const beforeClick = inputAcks;
    await privateImage.click({ position: { x: box.width * 0.25, y: box.height * 0.25 } });
    await expect.poll(() => inputAcks).toBeGreaterThanOrEqual(beforeClick + 2);
    await expect(page.getByRole("group", { name: "Live page", exact: true })).toBeFocused();
    for (const ch of marker) {
      const beforeKey = inputAcks;
      await page.keyboard.press(ch);
      await expect.poll(() => inputAcks).toBeGreaterThanOrEqual(beforeKey + 2);
    }
    const docBeforeSubmit = lastPrivateDoc;
    await page.keyboard.press("Enter");
    await expect
      .poll(() => visits.some((visit) => visit.includes(`marker=${marker}`)), { timeout: 15_000 })
      .toBe(true);
    await expect
      .poll(() => Boolean(lastPrivateDoc) && lastPrivateDoc !== docBeforeSubmit, { timeout: 15_000 })
      .toBe(true);
    await expect(page.getByText(origin, { exact: true })).toBeVisible();

    expect(privateSignals).toEqual([]);
    expect(leakedPayloads).toEqual([]);
    await expect(app.call("browser.snapshot", { tab: id }, ws)).rejects.toThrow(/owner has this tab/i);
    await expect(app.call("browser.read", { tab: id }, ws)).rejects.toThrow(/owner has this tab/i);

    const { code } = (await app.call("devices.pair_start", { role: "owner", every: true })) as {
      code: string;
    };
    const pairedRes = await fetch(app.url + "/api/pair", {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ code }),
    });
    const { token: pairedToken } = (await pairedRes.json()).ok as { token: string };
    const paired = caller(app.url, pairedToken);
    await expect(paired("browser.watch", { tab: id, on: true }, ws)).rejects.toThrow(/Only the owner/);
    await expect(paired("browser.hand_back", { tab: id }, ws)).rejects.toThrow(/Only the owner/);
    expect(JSON.stringify(await paired("browser.tab", { tab: id }, ws))).not.toMatch(sensitive);

    const duringTab = (await app.call("browser.tab", { tab: id }, ws)) as {
      state: string;
      url: string;
      title: string;
      reason: string | null;
    };
    expect(duringTab).toMatchObject({
      state: "person",
      url: publicUrl,
      title: "Public desk",
      reason: "Private entry",
    });
    expect(JSON.stringify(duringTab)).not.toMatch(sensitive);
    expect(JSON.stringify(await app.call("browser.history", { tab: id }, ws))).not.toMatch(sensitive);
    expect(JSON.stringify(await app.call("browser.steps", { tab: id }, ws))).not.toMatch(sensitive);

    inPrivate = false;
    await handBack.click();
    await expect(page.getByLabel("Address", { exact: true })).toHaveValue("about:blank", {
      timeout: 15_000,
    });
    await expect(startPrivate).toBeVisible();
    await expect(handBack).toHaveCount(0);
    await expect(page.getByRole("button", { name: "Take over", exact: true })).toBeVisible();
    await expect(
      page.getByText("Handing back closes this page and returns a blank tab to the agent."),
    ).toHaveCount(0);
    await expect(page.getByRole("img", { name: "Live view of about:blank", exact: true })).toBeVisible({
      timeout: 15_000,
    });

    const returnedTab = (await app.call("browser.tab", { tab: id }, ws)) as {
      state: string;
      url: string;
      title: string;
      reason: string | null;
    };
    expect(returnedTab).toMatchObject({
      state: "agent",
      url: "about:blank",
      title: expect.stringMatching(/^(?:about:blank)?$/),
      reason: null,
    });

    const ownerSnapshot = await app.call("browser.snapshot", { tab: id }, ws);
    expect(ownerSnapshot).toMatchObject({
      tab: id,
      state: "agent",
      url: "about:blank",
      title: expect.stringMatching(/^(?:about:blank)?$/),
    });
    expect(JSON.stringify(ownerSnapshot)).not.toMatch(sensitive);

    let agentSnapshot: unknown;
    const checkPrompt = "Check the handed-back browser tab";
    app.ai.turns.push({
      when: checkPrompt,
      steps: [
        () => ({ tool: { name: "browser.snapshot", input: { tab: id } } }),
        (out) => {
          agentSnapshot = out[0];
          return { text: "Checked the blank tab." };
        },
      ],
    });
    const chat = (await app.call("conversations.create", { title: "After private entry" }, ws)) as {
      id: string;
    };
    await app.call("messages.send", { conversation_id: chat.id, text: checkPrompt }, ws);
    await expect.poll(() => agentSnapshot, { timeout: 20_000 }).toBeDefined();
    const agentText = JSON.stringify(agentSnapshot);
    expect(agentText).toContain("about:blank");
    expect(agentText).not.toMatch(sensitive);
    expect(agentText).not.toContain("Public desk");

    const persisted = JSON.stringify({
      history: await app.call("browser.history", {}, ws),
      tabHistory: await app.call("browser.history", { tab: id }, ws),
      steps: await app.call("browser.steps", { tab: id }, ws),
      recordings: await app.call("browser.recordings", {}, ws),
      downloads: await app.call("browser.downloads", { tab: id }, ws),
      tabs: await app.call("browser.tabs", {}, ws),
    });
    expect(persisted).not.toMatch(sensitive);
    expect(leakedPayloads).toEqual([]);
    expect(
      await page.evaluate(() => JSON.stringify([localStorage, sessionStorage, window.location.href])),
    ).not.toMatch(sensitive);
  } finally {
    await app.call("browser.stop", {}, ws).catch(() => {});
    site.close();
  }
});
