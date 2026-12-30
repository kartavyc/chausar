import { expect, test } from "./fixtures";
import { joinReader, readerTeam } from "./paired-readers";

test("one confirmed mobile view gets shared access history and loses the open view when delegation ends", async ({
  app,
  browser,
  page,
}, info) => {
  const team = await readerTeam(app);
  const route = "/settings/team-admin";
  const context = await browser.newContext({ viewport: { width: 390, height: 844 } });
  const phone = await context.newPage();
  try {
    await joinReader(app, team, phone, "member");
    await app.open(page, route, team.shared_id);
    const button = (name: string) => page.getByRole("button", { name, exact: true });
    await expect(page.getByText("No team admin assigned", { exact: true })).toBeVisible();
    await button("Review admin access").click();
    const dialog = page.getByRole("dialog");
    await expect(dialog).toContainText(team.first_name);
    await expect(dialog).toContainText(team.second_name);
    await dialog.getByRole("button", { name: "Give admin access" }).click();
    await expect(page.getByText("Current team admin · Indira", { exact: true })).toBeVisible();

    await phone.evaluate(
      ([host, ws]) => {
        localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi" }));
        localStorage.setItem("chausar.workspace", JSON.stringify({ [host]: ws }));
        sessionStorage.setItem("chausar.window-workspace." + host, ws);
      },
      [new URL(app.url).host, team.shared_id] as const,
    );
    await phone.goto(app.url + route);
    const history = phone.getByRole("searchbox", { name: "ऐक्सेस का इतिहास खोजें" });
    await expect(history).toBeVisible();
    await expect(phone.getByRole("heading", { name: "टीम एडमिन", exact: true })).toHaveCount(1);
    await expect(phone.getByRole("listitem").filter({ hasText: "टीम एडमिन की पहुँच दी गई" })).toBeVisible();
    await phone.getByRole("combobox", { name: "बदलाव का प्रकार" }).click();
    await expect(phone.getByRole("option", { name: "कस्टम भूमिकाएँ बदलीं" })).toHaveCount(0);
    await phone.getByRole("option", { name: "टीम एडमिन की पहुँच दी गई" }).click();
    const granted = phone.getByRole("listitem").filter({ hasText: "टीम एडमिन की पहुँच दी गई" });
    await granted.getByText("डिवाइस की जानकारी").click();
    await granted.getByRole("button", { name: "सिर्फ़ यह डिवाइस" }).click();
    await expect(phone.getByRole("button", { name: "सभी डिवाइस दिखाएँ" })).toBeVisible();
    await expect(phone.getByRole("button", { name: "यह डिवाइस ढूँढें" })).toHaveCount(0);
    await expect(phone.getByRole("button", { name: "साथी की पहुँच जाँचें" })).toBeVisible();
    await expect(phone.getByRole("button", { name: "एडमिन की पहुँच हटाएँ" })).toHaveCount(0);
    await expect(phone.locator("body")).not.toContainText("Omi’s desk");
    await expect
      .poll(() => phone.evaluate(() => document.documentElement.scrollWidth))
      .toBeLessThanOrEqual(390);

    await phone.screenshot({ path: info.outputPath("team-history-hi.png") });
    await button("End admin access").click();
    await dialog.getByRole("button", { name: "End admin access", exact: true }).click();
    await expect(page.getByText("No team admin assigned", { exact: true })).toBeVisible();
    await expect(history).toHaveCount(0);
    await expect(phone.getByRole("listitem").filter({ hasText: "टीम एडमिन की पहुँच दी गई" })).toHaveCount(0);
    await phone.reload();
    await expect(phone.getByRole("navigation").first()).toBeVisible();
    await expect(history).toHaveCount(0);
  } finally {
    await context.close();
  }
});

test("review and cancel a manager's exact devices before allowing a single agent reduction", async ({
  fresh,
  page,
  browser,
}) => {
  const team = await readerTeam(fresh);
  const ws = team.shared_id;
  const agent = (await fresh.call("agents.create", { name: "Workshop orders" }, ws)) as { id: string };
  const phone = await browser.newPage({ viewport: { width: 390, height: 844 } });
  const extra = await browser.newPage();
  const viewer = await browser.newPage();
  try {
    await joinReader(fresh, team, phone, "member");
    const additional = await joinReader(fresh, team, extra, "peer");
    const readOnly = await joinReader(fresh, team, viewer, "viewer");
    await fresh.open(page, "/settings/team-admin", ws);
    await page.getByRole("button", { name: "Look around first" }).click();
    const review = page.getByRole("button", { name: "Review admin access" });
    const dialog = page.getByRole("dialog");
    const select = async () => {
      await review.click();
      for (const id of [additional.id, readOnly.id]) {
        const group = dialog.getByRole("group").filter({ hasText: id.slice(-6) });
        await group.getByRole("checkbox", { name: /Workshop orders/ }).press("Space");
      }
      await dialog.getByRole("button", { name: "Review changes" }).click();
      await expect(dialog).toContainText(additional.id.slice(-6));
      await expect(dialog).toContainText(readOnly.id.slice(-6));
    };
    await select();
    await dialog.getByRole("button", { name: "Cancel" }).click();
    await expect(page.getByText("No team admin assigned")).toBeVisible();
    await select();
    await dialog.getByRole("button", { name: "Give admin access" }).click();
    await expect(page.getByText("Current team admin · Indira")).toBeVisible();
    await phone.evaluate(
      ([host, ws]) => {
        localStorage.setItem("chausar.workspace", JSON.stringify({ [host]: ws }));
        sessionStorage.setItem("chausar.window-workspace." + host, ws);
      },
      [new URL(fresh.url).host, ws] as const,
    );
    await phone.goto(fresh.url + "/settings/team-admin");
    await phone.getByRole("button", { name: "Review teammate access" }).click();
    const editor = phone.getByRole("dialog");
    await editor.getByRole("combobox", { name: "Teammate and device" }).click();
    await phone
      .getByRole("option")
      .filter({ hasText: additional.id.slice(-6) })
      .click();
    await expect(editor.getByRole("combobox", { name: "Teammate and device" })).toContainText(
      additional.id.slice(-6),
    );
    await editor.getByRole("combobox", { name: "Workshop orders" }).click();
    await phone.getByRole("option", { name: "Read chats", exact: true }).click();
    await editor.getByRole("button", { name: "Review changes" }).click();
    await expect(editor).toContainText(additional.id.slice(-6));
    await expect(editor).not.toContainText(readOnly.id.slice(-6));
    await editor.getByRole("button", { name: "Save agent limits" }).click();
    await expect(editor.getByRole("status")).toContainText("Agent limits saved");
    const me = await (await additional.post("people.me", {})).json();
    expect(me.ok.agents[agent.id]).toBe("view");
    const other = await (await readOnly.post("people.me", {})).json();
    expect(other.ok.agents ?? null).toBeNull();
  } finally {
    await Promise.all([phone.close(), extra.close(), viewer.close()]);
  }
});

test("a history reader reconnects without management rights and loses the log on downgrade", async ({
  app,
  page,
  browser,
}) => {
  const team = await readerTeam(app);
  const ws = team.shared_id;
  const route = "/settings/team-admin";
  const phone = await browser.newPage({ viewport: { width: 360, height: 780 } });
  try {
    const reader = await joinReader(app, team, phone, "member");
    await app.open(page, route, ws);
    const review = page.getByRole("button", { name: "Review history access" });
    const dialog = page.getByRole("dialog", { name: "Review history access" });
    await review.press("Enter");
    await expect(dialog).toContainText(team.first_name);
    await expect(dialog).toContainText(reader.id.slice(-6));
    await expect(dialog).toContainText("latest 500");
    await expect(dialog).toContainText("no power to change access");
    await page.keyboard.press("Escape");
    await expect(dialog).toHaveCount(0);
    expect((await reader.post("team_access.history", {})).status()).toBe(403);
    await review.press("Enter");
    await dialog.getByRole("button", { name: "Allow history reading" }).press("Space");
    await expect(page.getByText("Can read history only · Indira")).toBeVisible();
    await expect(page.getByRole("button", { name: "Review admin access" })).toHaveCount(0);
    for (const op of ["devices.history", "team_access.review"]) {
      expect((await reader.post(op, {})).status()).toBe(403);
    }

    await phone.evaluate(
      ([host, workspace]) => {
        localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi" }));
        localStorage.setItem("chausar.workspace", JSON.stringify({ [host]: workspace }));
        sessionStorage.setItem("chausar.window-workspace." + host, workspace);
      },
      [new URL(app.url).host, ws] as const,
    );
    let disconnect: (() => Promise<void>) | undefined;
    let hold = false;
    const held: (() => void)[] = [];
    await phone.routeWebSocket("**/rpc", (socket) => {
      const server = socket.connectToServer();
      disconnect = () => socket.close();
      const reads = new Set<number>();
      socket.onMessage((raw) => {
        const frame = JSON.parse(String(raw));
        if (hold && frame.op === "team_access.history") reads.add(frame.id);
        server.send(raw);
      });
      server.onMessage((raw) => {
        if (reads.delete(JSON.parse(String(raw)).id)) held.push(() => socket.send(raw));
        else socket.send(raw);
      });
    });
    await phone.goto(app.url + route);
    const granted = phone.getByRole("listitem").filter({ hasText: "टीम का इतिहास पढ़ने की अनुमति मिली" });
    await expect(granted).toBeVisible();
    await expect(phone.getByText("आप इस टीम की पहुँच का इतिहास पढ़ सकते हैं।")).toBeVisible();
    await expect(phone.getByRole("button", { name: "साथी की पहुँच जाँचें" })).toHaveCount(0);
    await expect(phone.locator("body")).not.toContainText("Omi’s desk");
    await expect
      .poll(() => phone.evaluate(() => document.documentElement.scrollWidth))
      .toBeLessThanOrEqual(360);

    hold = true;
    await disconnect!();
    await expect.poll(() => held.length).toBeGreaterThan(0);
    await expect(granted).toHaveCount(0);
    hold = false;
    for (const release of held) release();
    await expect(granted).toBeVisible();
    await app.call("devices.set_role", { id: reader.id, role: "viewer" }, ws);
    await expect(granted).toHaveCount(0);
    await expect(page.getByText("No team admin assigned", { exact: true })).toBeVisible();
    await expect(phone.getByRole("searchbox", { name: "ऐक्सेस का इतिहास खोजें" })).toHaveCount(0);
    await app.call("devices.set_role", { id: reader.id, role: "member" }, ws);
    await phone.reload();
    await expect(phone.getByRole("navigation").first()).toBeVisible();
    expect((await reader.post("team_access.history", {})).status()).toBe(403);
    await expect(granted).toHaveCount(0);
  } finally {
    await phone.close();
  }
});
