import { expect, sendFromHome, test } from "./fixtures";

/** A phone paired as a member (or a viewer) for one workspace, with a key of its own. */
async function member(
  url: string,
  call: (op: string, input: object) => Promise<unknown>,
  ws: string,
  role: "member" | "viewer" = "member",
) {
  const p = (await call("devices.pair_start", { name: "Shop phone", role, workspaces: [ws] })) as {
    code: string;
  };
  const r = await fetch(`${url}/api/pair`, {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ code: p.code, name: "Shop phone" }),
  });
  const { ok } = (await r.json()) as { ok: { token: string } };
  return ok.token;
}

test("a member sees the currency and time zone, and is not offered to change them", async ({ page, app }) => {
  const ws = await app.workspace("Kamal Opticians", { gemini: true });
  const token = await member(app.url, (op, input) => app.call(op, input), ws);
  await page.addInitScript(
    ([host, id]) => localStorage.setItem("chausar.workspace", JSON.stringify({ [host]: id })),
    [new URL(app.url).host, ws] as const,
  );
  await page.goto(`${app.url}/#token=${token}`);
  await page.goto(`${app.url}/settings/workspace`);
  await expect(page.getByText("Only the owner can change these.")).toBeVisible();
  await expect(page.getByText(/\(INR\)|\(USD\)/)).toBeVisible();
  await expect(page.getByRole("combobox", { name: "Currency" })).toHaveCount(0);
  await expect(page.getByRole("combobox", { name: "Time zone" })).toHaveCount(0);
  // The name is still theirs to change.
  await expect(page.getByRole("textbox", { name: "Name" })).toBeEditable();
  await page.goto(`${app.url}/settings/routines`);
  await expect(page.getByRole("heading", { name: "Settings", exact: true })).toBeVisible();
  await expect(page.getByRole("radio", { name: "All workspaces" })).toHaveCount(0);
  await expect(page.locator('a[href="/settings/routines"]')).toHaveCount(0);
});

test("the owner can change them", async ({ page, app }) => {
  const ws = await app.workspace("Kamal Opticians 2", { gemini: true });
  await app.open(page, "/settings/workspace", ws);
  await expect(page.getByRole("combobox", { name: "Currency" })).toBeVisible();
  await expect(page.getByText("Only the owner can change these.")).toHaveCount(0);
});

/** A member is shown what is the owner's as text, never as a button that can only be refused. */
test("a member walks the owner's things and finds nothing that can only fail", async ({ browser, app }) => {
  const ws = await app.workspace("Kamal Opticians 3", { gemini: true });
  const helper = (await app.call(
    "agents.create",
    { name: "Helper", instructions: "Count the frames." },
    ws,
  )) as {
    id: string;
  };
  await app.call("agents.pause", { id: helper.id }, ws);
  await app.call(
    "permissions.save",
    { policy: { title: "Reply to customers", rule: "allow", scope: { tools: ["messages.send"] } } },
    ws,
  );
  // The owner's own chat makes a request that waits for an answer.
  const own = await browser.newPage();
  await app.open(own, "/", ws);
  await sendFromHome(own, "Make an advert for the frames");
  await expect(own.getByRole("article", { name: /Generate a picture/ })).toBeVisible();
  const [request] = (await app.call("approvals.list", {}, ws)) as { id: string }[];

  const token = await member(app.url, (op, input) => app.call(op, input), ws);
  const page = await browser.newPage();
  await page.addInitScript(
    ([host, id]) => localStorage.setItem("chausar.workspace", JSON.stringify({ [host]: id })),
    [new URL(app.url).host, ws] as const,
  );
  const refused: string[] = [];
  page.on("response", async (r) => {
    if (!r.url().includes("/api/op/") || r.ok()) return;
    const b = (await r.json().catch(() => ({}))) as { error?: { code?: string } };
    if (b.error?.code === "denied") refused.push(new URL(r.url()).pathname);
  });
  await page.goto(`${app.url}/#token=${token}`);

  await page.goto(`${app.url}/agents`);
  await expect(page.getByRole("link", { name: /Helper/ })).toBeVisible();
  await expect(page.getByRole("button", { name: "New agent" })).toHaveCount(0);
  await expect(page.getByRole("button", { name: "Resume" })).toHaveCount(0);

  await page.goto(`${app.url}/agents/${helper.id}`);
  await expect(page.getByText("Count the frames.")).toBeVisible();
  await expect(page.getByText("Only the owner can change this.")).toBeVisible();
  await expect(page.getByRole("textbox", { name: "How it should work" })).toHaveCount(0);
  await page.getByRole("main").getByRole("button", { name: "More", exact: true }).click();
  await expect(page.getByRole("menuitem", { name: "Resume" })).toHaveCount(0);
  await expect(page.getByRole("menuitem", { name: "Make a copy" })).toHaveCount(0);
  // Deleting for good is the owner's alone; archiving stays.
  await expect(page.getByRole("menuitem", { name: "Delete" })).toHaveCount(0);
  await expect(page.getByRole("menuitem", { name: "Archive" })).toBeVisible();
  await page.keyboard.press("Escape");
  await page.getByRole("radio", { name: "What it may do" }).click();
  await expect(page.getByText("Only the owner can change this.")).toBeVisible();
  await expect(page.getByRole("radiogroup", { name: "How far it goes alone" })).toHaveCount(0);
  await expect(page.getByRole("button", { name: "Give" })).toHaveCount(0);

  await page.goto(`${app.url}/permissions`);
  await expect(page.getByText("Reply to customers")).toBeVisible();
  await expect(page.getByRole("button", { name: "Remove" })).toHaveCount(0);

  await page.goto(`${app.url}/settings`);
  await expect(page.getByRole("link", { name: "Phones and computers" })).toHaveCount(0);
  await page.goto(`${app.url}/settings/workspace`);
  await expect(page.getByText("Only the owner can change these.")).toBeVisible();

  expect(request).toBeTruthy();
  await page.goto(`${app.url}/approvals`);
  await expect(page.getByText("Only the owner can answer this.")).toBeVisible();
  await expect(page.getByRole("button", { name: /^Pay|^Allow|^Yes/ })).toHaveCount(0);
  // The owner's conversation: a member writes in it, but deletes nothing in it for good.
  await page.goto(`${app.url}/chat`);
  await page
    .getByRole("link", { name: /advert/i })
    .first()
    .click();
  await expect(page.getByRole("textbox", { name: /Message/ })).toBeVisible();
  await page.getByRole("button", { name: "More for this conversation" }).click();
  await expect(page.getByRole("menuitem", { name: "Archive" })).toBeVisible();
  await expect(page.getByRole("menuitem", { name: "Delete" })).toHaveCount(0);
  await page.keyboard.press("Escape");
  const said = page.getByRole("article").first();
  await said.hover();
  await said.getByRole("button", { name: "More for this message" }).click();
  await expect(page.getByRole("menuitem", { name: "Pin" })).toBeVisible();
  await expect(page.getByRole("menuitem", { name: "Delete" })).toHaveCount(0);
  await page.keyboard.press("Escape");

  expect(refused).toEqual([]);
});

/** A viewer looks at everything and is offered nothing to change. */
test("a viewer walks the workspace and is offered nothing to change", async ({ browser, app }) => {
  const ws = await app.workspace("Kamal Opticians 4", { gemini: true });
  const own = await browser.newPage();
  await app.open(own, "/", ws);
  await sendFromHome(own, "Make an advert for the frames");
  await expect(own.getByRole("article", { name: /Generate a picture/ })).toBeVisible();
  await app.call("tasks.create", { title: "Count the frames" }, ws);

  const token = await member(app.url, (op, input) => app.call(op, input), ws, "viewer");
  const page = await browser.newPage();
  await page.addInitScript(
    ([host, id]) => localStorage.setItem("chausar.workspace", JSON.stringify({ [host]: id })),
    [new URL(app.url).host, ws] as const,
  );
  const refused: string[] = [];
  page.on("response", async (r) => {
    if (!r.url().includes("/api/op/") || r.ok()) return;
    const b = (await r.json().catch(() => ({}))) as { error?: { code?: string } };
    if (b.error?.code === "denied") refused.push(new URL(r.url()).pathname);
  });
  await page.goto(`${app.url}/#token=${token}`);
  const main = page.getByRole("main");

  await page.goto(`${app.url}/`);
  await expect(main.getByRole("heading").first()).toBeVisible();
  await expect(main.getByRole("textbox")).toHaveCount(0);

  await page.goto(`${app.url}/chat`);
  await page
    .getByRole("link", { name: /advert/i })
    .first()
    .click();
  await expect(page.getByText("You can look here. Only people who may work here can write.")).toBeVisible();
  await expect(page.getByRole("textbox", { name: /Message/ })).toHaveCount(0);
  await expect(page.getByRole("button", { name: "More for this conversation" })).toHaveCount(0);
  const resultsButton = page.getByRole("button", { name: "Files and results", exact: true });
  await resultsButton.click();
  const usage = page.getByRole("dialog", { name: "Chat history and AI usage" });
  const more = page.getByRole("button", { name: "More for this conversation", exact: true });
  const checkUsage = async (compact = false) => {
    if (compact) await more.click();
    await page
      .getByRole(compact ? "menuitem" : "button", { name: "Chat history and AI usage", exact: true })
      .click();
    await expect(usage.getByText(/Your chat stays intact/)).toBeVisible();
    await expect(usage.getByRole("button", { name: /Shorten|Save|Update|Edit/ })).toHaveCount(0);
    await expect(usage.getByText(/Account limits for/)).toHaveCount(0);
    const policy = usage.getByText("Automatic summaries", { exact: true });
    if (await policy.count()) await policy.click();
    await expect(usage.getByRole("combobox")).toHaveCount(0);
    await page.keyboard.press("Escape");
    await expect(usage).toHaveCount(0);
  };
  const picker = page.getByRole("dialog", { name: "Files and results" });
  await expect(picker).toBeVisible();
  await expect(picker.getByRole("button", { name: /Edit|Send|Delete|Post|Add to dashboard/ })).toHaveCount(0);
  await page.keyboard.press("Escape");
  await expect(picker).toHaveCount(0);
  await checkUsage();
  const prior = page.viewportSize()!;
  await page.setViewportSize({ width: 390, height: 844 });
  await more.click();
  await expect(page.getByRole("menuitem", { name: /Rename|Delete|Edit|Archive|Pin|Clear/ })).toHaveCount(0);
  await page.getByRole("menuitem", { name: "Files and results", exact: true }).click();
  await expect(picker).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(picker).toHaveCount(0);
  await expect(more).toBeFocused();

  // The compact menu must return keyboard focus after its dialog closes.
  await page.emulateMedia({ reducedMotion: "no-preference" });
  await more.press("Enter");
  await page.getByRole("menuitem", { name: "Chat history and AI usage", exact: true }).press("Enter");
  await expect(usage.getByRole("button", { name: "Close" })).toBeFocused();
  await page.keyboard.press("Escape");
  await expect(usage).toHaveCount(0);
  await expect(more).toBeFocused();
  await page.emulateMedia({ reducedMotion: "reduce" });

  await checkUsage(true);
  await page.setViewportSize(prior);
  const said = page.getByRole("article").first();
  await said.hover();
  await expect(said.getByRole("button", { name: "Reply to this" })).toHaveCount(0);
  await said.getByRole("button", { name: "More for this message" }).click();
  await expect(page.getByRole("menuitem", { name: /Pin|React|Delete|Edit/ })).toHaveCount(0);
  await page.keyboard.press("Escape");
  if (process.env.OUT) await page.screenshot({ path: `${process.env.OUT}/viewer-chat-1440.png` });

  await page.goto(`${app.url}/chat/new`);
  await expect(page.getByText("You can look here. Only people who may work here can write.")).toBeVisible();

  await page.goto(`${app.url}/agents`);
  await expect(main.getByRole("button", { name: /Message|Pause|New agent/ })).toHaveCount(0);

  await page.goto(`${app.url}/work`);
  await expect(page.getByText("Count the frames")).toBeVisible();
  await expect(page.getByRole("button", { name: "New task" })).toHaveCount(0);
  await page.getByText("Count the frames").click();
  await expect(page.getByRole("button", { name: /Mark as done|Drop it/ })).toHaveCount(0);

  await page.goto(`${app.url}/settings/workspace`);
  await expect(page.getByRole("textbox", { name: "Name" })).not.toBeEditable();
  await page.goto(`${app.url}/settings/data`);
  await expect(page.getByRole("button", { name: "Back up now" })).toHaveCount(0);

  expect(refused).toEqual([]);
});
