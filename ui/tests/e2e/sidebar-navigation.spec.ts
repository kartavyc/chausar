import { desktopComputers, linkComputer } from "./computers";
import { expect, test } from "./fixtures";
import { caller } from "./seed";

const layouts = [
  { language: "en", sidebar: "open", nav: "Main", labels: ["AI usage", "Plans and credits", "Servers"] },
  { language: "hi", sidebar: "rail", nav: "मुख्य", labels: ["एआई का उपयोग", "प्लान और क्रेडिट", "सर्वर"] },
] as const;

for (const { language, sidebar, nav, labels } of layouts) {
  test(`keyboard navigation opens the existing settings pages in the ${sidebar} sidebar`, async ({
    app,
    page,
  }) => {
    const ws = await app.workspace("Paper studio");
    await desktopComputers(page, app, ws, []);
    await page.addInitScript((prefs) => localStorage.setItem("chausar.prefs", JSON.stringify(prefs)), {
      language,
      sidebar,
    });
    await page.goto("http://tauri.localhost/");
    const main = page.getByRole("navigation", { name: nav, exact: true });
    const pages = ["usage", "billing", "servers"];
    const first = main.getByRole("link", { name: labels[0], exact: true });
    const more = main.getByRole("button", { name: language === "en" ? "Tools" : "टूल", exact: true });
    await expect(more).toHaveAttribute("aria-expanded", "false");
    await expect(first).toHaveCount(0);
    const daily =
      language === "en"
        ? ["Today", "Chat", "Inbox", "Customers", "Money", "Work"]
        : ["आज", "चैट", "इनबॉक्स", "ग्राहक", "पैसा", "काम"];
    const paths = ["/", "/chat", "/inbox", "/customers", "/money", "/work"];
    const links = main.getByRole("link");
    for (const [index, label] of daily.entries()) {
      await expect(links.nth(index)).toHaveAccessibleName(label);
      await expect(links.nth(index)).toHaveAttribute("href", paths[index]!);
      await expect(links.nth(index)).toBeInViewport({ ratio: 1 });
    }
    await expect(links.first()).toHaveAttribute("aria-current", "page");
    await expect(more).toBeInViewport({ ratio: 1 });
    await expect(main.locator('a[href="/agents"]')).toHaveCount(0);
    await expect(main.locator("[data-sidebar-row]")).toHaveCount(0);
    await links.nth(1).press("Enter");
    await expect(links.nth(1)).toHaveAttribute("aria-current", "page");
    await links.first().press("Enter");
    await expect(page).toHaveURL("http://tauri.localhost/");
    await more.press("Enter");
    await first.focus();
    for (const [index, label] of labels.entries()) {
      const link = main.getByRole("link", { name: label, exact: true });
      await expect(link).toHaveAttribute("href", `/settings/${pages[index]}`);
      await expect(link).toBeFocused();
      await page.keyboard.press("Enter");
      await expect(page).toHaveURL(`http://tauri.localhost/settings/${pages[index]}`);
      await expect(page.getByRole("main").getByRole("heading", { name: label, exact: true })).toBeVisible();
      await expect(main.locator('[aria-current="page"]')).toHaveCount(1);
      await expect(link).toHaveAttribute("aria-current", "page");
      if (index === 0) {
        await page.keyboard.press("Tab");
        await expect(
          main.getByRole("button", {
            name: language === "en" ? "Plan limits" : "प्लान की सीमाएँ",
            exact: true,
          }),
        ).toBeFocused();
      }
      if (index < labels.length - 1) await page.keyboard.press("Tab");
    }
    await main.getByRole("link", { name: labels[2], exact: true }).press("Escape");
    await expect(more).toBeFocused();
    await expect(more).toHaveAttribute("aria-expanded", "false");
    await expect(first).toHaveCount(0);
    await page.goBack();
    await expect(main.getByRole("link", { name: labels[1], exact: true })).toHaveAttribute(
      "aria-current",
      "page",
    );
  });
}

// OpenBot's Tasks, Schedule, Library, CRM, Email and Dashboard open the matching Chausar
// work areas. Credits and Pricing both use the existing provider-backed billing page.
const destinations = [
  { path: "/work", en: "Work", hi: "काम" },
  { path: "/money", en: "Money", hi: "पैसा" },
  { path: "/calendar", en: "Calendar", hi: "कैलेंडर" },
  { path: "/content", en: "Content", hi: "सामग्री" },
  { path: "/connections", en: "Connections", hi: "कनेक्शन" },
  { path: "/routines", en: "Routines", hi: "नियमित काम" },
  { path: "/workflows", en: "Workflows", hi: "वर्कफ़्लो" },
  { path: "/files", en: "Files", hi: "फ़ाइलें" },
  { path: "/customers", en: "Customers", hi: "ग्राहक" },
  { path: "/inbox", en: "Inbox", hi: "इनबॉक्स" },
  { path: "/dashboards", en: "Dashboards", hi: "डैशबोर्ड" },
  { path: "/market", en: "Marketplace", hi: "बाज़ार" },
  { path: "/settings", en: "Settings", hi: "सेटिंग" },
  { path: "/settings/servers", en: "Servers", hi: "सर्वर" },
  { path: "/settings/billing", en: "Plans and credits", hi: "प्लान और क्रेडिट" },
  { path: "/agents", en: "Agents", hi: "एजेंट" },
  { path: "/settings/usage", en: "AI usage", hi: "एआई का उपयोग" },
];
const desktop = "http://tauri.localhost";

for (const layout of [
  {
    language: "en",
    sidebar: "open",
    role: "member",
    navName: "Main",
    computersName: "Computers",
    thisComputer: "This computer",
    unread: "unread messages",
    workspace: "Workspace",
    more: "Tools",
    billingSetup: "Billing provider address",
  },
  {
    language: "hi",
    sidebar: "rail",
    role: "viewer",
    navName: "मुख्य",
    computersName: "कंप्यूटर",
    thisComputer: "यह कंप्यूटर",
    unread: "बिना पढ़े संदेश",
    workspace: "कार्यक्षेत्र",
    more: "टूल",
    billingSetup: "बिलिंग प्रदाता का पता",
  },
] as const) {
  test(`the ${layout.sidebar} desktop sidebar opens all destinations and keeps login and workspace history`, async ({
    app,
    second,
    page,
  }) => {
    const { language, sidebar, role, workspace } = layout;
    const localName = `Paper studio (${language})`;
    const otherName = `Binder studio (${language})`;
    const local = await app.workspace(localName);
    const other = await app.workspace(otherName);
    await app.call("files.write", { path: "Paper checklist.txt", text: "Sample paper stock" }, local);
    await app.call("files.write", { path: "Binder checklist.txt", text: "Sample binder stock" }, other);
    const shared = await second.workspace("Print studio");
    const agent = (await second.call("agents.create", { name: "Proofreader" }, shared)) as { id: string };
    const hidden = await second.workspace("Private print room");
    await second.call("agents.create", { name: "Private typesetter" }, hidden);
    const remote = await linkComputer(second, shared, role);
    if (role === "viewer") {
      const { device_id } = (await caller(second.url, remote.token)("people.me", {}, shared)) as {
        device_id: string;
      };
      await second.call(
        "devices.set_agents",
        { id: device_id, workspace_id: shared, agents: { [agent.id]: "view" } },
        shared,
      );
    }

    await desktopComputers(page, app, other, [remote]);
    await page.setViewportSize({ width: 1440, height: 960 });
    await page.addInitScript((prefs) => localStorage.setItem("chausar.prefs", JSON.stringify(prefs)), {
      language,
      sidebar,
      lookedAround: [local],
    });
    await page.goto(desktop + "/agents");
    const nav = page.getByRole("navigation", { name: layout.navName, exact: true });
    const main = page.getByRole("main");
    const link = (name: string) => nav.getByRole("link", { name, exact: true });
    const heading = (name: string) => main.getByRole("heading", { name, exact: true });
    const workspaceButton = (name: string) =>
      nav.getByRole("button", { name: `${workspace}: ${name}`, exact: true });
    const overflow = nav.getByRole("button", { name: layout.more, exact: true });
    const workspaceChoice = (name: string) => page.getByRole("menuitemcheckbox", { name, exact: true });
    await workspaceButton(otherName).press("Enter");
    await workspaceChoice(localName).press("Enter");
    await expect(workspaceButton(localName)).toBeVisible();

    await overflow.press("Space");
    await expect(overflow).toHaveAttribute("aria-expanded", "true");
    for (const route of destinations) {
      const label = route[language];
      await test.step(`Open ${route.path} from the sidebar`, async () => {
        const destination = link(label);
        await expect(destination).toHaveAttribute("href", route.path);
        await destination.press("Enter");
        await expect(page).toHaveURL(desktop + route.path);
        await expect(heading(label)).toBeVisible();
        await expect(destination).toHaveAttribute("aria-current", "page");
        await expect(nav.locator('[aria-current="page"]')).toHaveCount(1);
        await expect(workspaceButton(localName)).toBeVisible();
        if (route.path === "/files") {
          await expect(main.getByText("Paper checklist.txt", { exact: true })).toBeVisible();
          await expect(main.getByText("Binder checklist.txt", { exact: true })).toHaveCount(0);
        }
        if (route.path === "/settings/billing")
          await expect(main.getByLabel(layout.billingSetup)).toBeVisible();
      });
    }

    const [usage, plans, servers] = layouts[language === "en" ? 0 : 1].labels;
    const agentPage = language === "en" ? "Agents" : "एजेंट";
    const settings = language === "en" ? "Settings" : "सेटिंग";
    await page.goBack();
    await expect(link(agentPage)).toHaveAttribute("aria-current", "page");
    await page.goForward();
    await expect(link(usage)).toHaveAttribute("aria-current", "page");

    const computers = page.getByRole("navigation", { name: layout.computersName, exact: true });
    // The unread badge can arrive after the computer button renders.
    const computer = (name: string) =>
      computers
        .getByRole("button", { name, exact: true })
        .or(computers.getByRole("button", { name: `${name}, ${layout.unread}`, exact: true }));
    const teammate = computer(remote.id);
    await teammate.click();
    await expect(teammate).toHaveAttribute("aria-pressed", "true");
    await expect(workspaceButton("Print studio")).toBeVisible();
    await expect(main.getByText("Proofreader", { exact: true })).toBeVisible();
    await expect(main.getByText("Private typesetter", { exact: true })).toHaveCount(0);
    await workspaceButton("Print studio").press("Enter");
    await expect(workspaceChoice("Print studio")).toHaveAttribute("aria-checked", "true");
    await expect(workspaceChoice("Private print room")).toHaveCount(0);
    await page.keyboard.press("Escape");
    for (const name of [usage, plans, servers]) await expect(link(name)).toHaveCount(0);
    await expect(
      nav.getByRole("button", { name: language === "en" ? "Plan limits" : "प्लान की सीमाएँ", exact: true }),
    ).toHaveCount(0);
    if (role === "viewer") {
      if (await overflow.count()) await expect(overflow).toHaveAttribute("aria-expanded", "true");
      for (const name of ["काम", "नियमित काम", "वर्कफ़्लो", "फ़ाइलें", "इनबॉक्स", "डैशबोर्ड", "बाज़ार"]) {
        await expect(link(name)).toHaveCount(0);
      }
      await page.keyboard.press("Escape");
    } else {
      await expect(link("Files")).toHaveAttribute("href", "/files");
      await expect(link("Dashboards")).toHaveAttribute("href", "/dashboards");
    }
    await link(settings).press("Enter");
    await expect(heading(settings)).toBeVisible();
    await expect(link(settings)).toHaveAttribute("aria-current", "page");
    await expect(workspaceButton("Print studio")).toBeVisible();

    await page.goBack();
    await expect(teammate).toHaveAttribute("aria-pressed", "true");
    await expect(link(agentPage)).toHaveAttribute("aria-current", "page");
    await expect(main.getByText("Proofreader", { exact: true })).toBeVisible();
    await page.goBack();
    await expect(computer(layout.thisComputer)).toHaveAttribute("aria-pressed", "true");
    await expect(link(usage)).toHaveAttribute("aria-current", "page");
    await expect(workspaceButton(localName)).toBeVisible();
    await expect(main.getByText(`${localName} ·`, { exact: false })).toBeVisible();
  });
}

test("Tools keeps agent shortcuts and folders available without crowding a fresh desktop", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Proof shop");
  await app.call("agents.create", { name: "Ira" }, ws);
  await desktopComputers(page, app, ws, []);
  await page.setViewportSize({ width: 1280, height: 800 });
  await page.goto(desktop + "/");
  const nav = page.getByRole("navigation", { name: "Main", exact: true });
  const button = (name: string) => nav.getByRole("button", { name, exact: true });
  const tools = button("Tools");
  const quick = nav.getByRole("button", { name: /Quick switch/ });
  const folder = button("New sidebar folder");
  await expect(tools).toHaveAttribute("aria-expanded", "false");
  await expect(quick).toHaveCount(0);
  await expect(folder).toHaveCount(0);
  await expect(button("Ira")).toHaveCount(0);
  await tools.press("Enter");
  await quick.press("Enter");
  await expect(page.getByRole("dialog", { name: "Agents and chats" })).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(quick).toBeFocused();
  await folder.press("Enter");
  const field = page.getByRole("textbox", { name: "Folder name" });
  await field.fill("Morning checks");
  await field.press("Enter");
  await expect(folder).toBeFocused();
  await expect(button("Morning checks")).toBeVisible();
  await button("Ira").press("Escape");
  await expect(tools).toBeFocused();
  await expect(button("Morning checks")).toHaveCount(0);
  await tools.press("Space");
  await expect(button("Morning checks")).toBeVisible();
  await button("Ira").press("Enter");
  await expect(page).toHaveURL(/\/chat\/new\?with=/);
  await expect(nav.getByRole("link", { name: "Chat", exact: true })).toHaveAttribute("aria-current", "page");
  await nav.getByRole("button", { name: /^Search/ }).press("Enter");
  const palette = page.getByRole("dialog", { name: "Search" });
  await palette.getByRole("combobox").fill("Home");
  await palette.getByRole("option", { name: "Today", exact: true }).click();
  await expect(page).toHaveURL(desktop + "/");
});

test("a small Mac keeps the traffic lights clear and restores the user's desktop navigation", async ({
  app,
  page,
}, info) => {
  const ws = await app.workspace("Paper and print studio");
  const port = Number(new URL(app.url).port);
  const start = port >= 49001 && port <= 49021 ? 49101 : 49001;
  const saved = Array.from({ length: 21 }, (_, i) => {
    const id = "127.0.0.1:" + (start + i);
    return { id, url: "http://" + id, name: "This computer", token: i % 2 ? app.token : "previous-" + i };
  });
  await desktopComputers(page, app, ws, saved);
  await page.addInitScript(() => Object.defineProperty(navigator, "platform", { value: "MacIntel" }));
  const probes: string[] = [];
  // Block any accidental contact with a program now occupying an old port.
  await page.route(
    (url) => saved.some((s) => s.id === url.host),
    (route) => {
      probes.push(new URL(route.request().url()).host);
      return route.abort();
    },
  );
  await page.setViewportSize({ width: 910, height: 610 });
  await page.goto(desktop + "/chat/new");
  const nav = page.getByRole("navigation", { name: "Main", exact: true });
  const toggle = page.getByRole("button", { name: "Show sidebar", exact: true });
  const workspace = page.getByRole("button", { name: "Workspace: Paper and print studio" });
  const more = nav.getByRole("button", { name: "Tools", exact: true });
  const verifyClearance = async () => {
    await expect
      .poll(() =>
        page.evaluate(() => {
          // Hit-test the reserved strip. Scrolled-out links can have
          // overlapping bounding boxes while clipped by the sidebar.
          const controls = new Set<Element>();
          for (let y = 0; y < 40; y += 2)
            for (let x = 0; x < 108; x += 2) {
              const control = document
                .elementFromPoint(x, y)
                ?.closest("button, a, input, [role=separator], [tabindex='0']");
              if (control) controls.add(control);
            }
          return Array.from(controls, (el) => el.getAttribute("aria-label") ?? el.tagName);
        }),
      )
      .toEqual([]);
  };
  await expect(toggle).toBeVisible();
  await expect(workspace).toBeVisible();
  await expect(page.getByRole("navigation", { name: "Computers" })).toHaveCount(0);
  await expect(page.getByRole("button", { name: /All computers|Add a computer/ })).toHaveCount(0);
  await expect(nav.getByRole("link", { name: "Work", exact: true })).toBeVisible();
  await expect(nav.getByRole("link", { name: "Files", exact: true })).toHaveCount(0);
  await verifyClearance();
  await toggle.press("Enter");
  const hide = nav.getByRole("button", { name: "Hide sidebar" });
  await expect(hide).toBeFocused();
  await hide.press("Space");
  await expect(toggle).toBeFocused();
  await toggle.press("Enter");
  await expect(hide).toBeFocused();
  await verifyClearance();
  await page.getByRole("separator", { name: "Sidebar width" }).press("Home");
  await verifyClearance();
  await more.press("Enter");
  await nav.getByRole("button", { name: "Pin Files", exact: true }).press("Enter");
  await nav.getByRole("link", { name: "Income plans", exact: true }).press("Enter");
  await nav.getByRole("link", { name: "Income plans", exact: true }).press("Escape");
  await expect(more).toBeFocused();
  await expect(nav.getByRole("link", { name: "Income plans" })).toHaveAttribute("aria-current", "page");
  await expect(nav.getByRole("link", { name: "Files", exact: true })).toBeVisible();
  await page.reload();
  await expect(nav.getByRole("button", { name: "Hide sidebar" })).toBeVisible();
  await expect(more).toHaveAttribute("aria-expanded", "false");
  await expect(nav.getByRole("link", { name: "Files", exact: true })).toBeVisible();
  await workspace.click();
  await page.getByRole("menuitem", { name: "Server", exact: true }).press("ArrowRight");
  await expect(page.getByRole("menuitemcheckbox", { name: "This computer", exact: true })).toHaveCount(1);
  await page.getByRole("menuitem", { name: "Previous addresses", exact: true }).press("ArrowRight");
  await expect(page.getByRole("menuitemcheckbox", { name: saved[1]!.id, exact: true })).toBeDisabled();
  await expect(page.getByRole("menuitemcheckbox", { name: saved[0]!.id, exact: true })).toBeEnabled();
  for (let i = 0; i < 3; i++) await page.keyboard.press("Escape");
  await page.setViewportSize({ width: 390, height: 610 });
  await toggle.press("Enter");
  const sheet = page.getByRole("dialog", { name: "Main" });
  await expect(sheet).toBeVisible();
  await expect(sheet.getByRole("link", { name: "Customers", exact: true })).toBeVisible();
  await expect(sheet.getByRole("link", { name: "Files", exact: true })).toBeVisible();
  await expect(sheet.getByRole("link", { name: "Income plans", exact: true })).toHaveAttribute(
    "aria-current",
    "page",
  );
  await verifyClearance();
  await page.keyboard.press("Escape");
  await expect(workspace).toHaveCount(0);
  await toggle.press("Enter");
  await sheet.getByRole("button", { name: "Tools", exact: true }).press("Space");
  await sheet.getByRole("link", { name: "Calendar", exact: true }).press("Enter");
  await expect(sheet).toHaveCount(0);
  await expect(page).toHaveURL(desktop + "/calendar");
  await page.setViewportSize({ width: 1280, height: 720 });
  await expect(more).toHaveAttribute("aria-expanded", "true");
  await nav.getByRole("link", { name: "Calendar", exact: true }).press("Escape");
  await expect(more).toBeFocused();
  await expect(nav.getByRole("link", { name: "Calendar", exact: true })).toHaveAttribute(
    "aria-current",
    "page",
  );
  await expect(workspace).toBeVisible();
  await expect(page.getByRole("navigation", { name: "Computers" })).toHaveCount(0);
  await verifyClearance();
  await page.screenshot({ path: info.outputPath("desktop-navigation.png") });
  expect(probes).toEqual([]);
  // Compare only addresses. Never include credentials in a failure report.
  expect(
    await page.evaluate(() =>
      JSON.parse(localStorage.getItem("chausar.servers")!).servers.map((s: { id: string }) => s.id),
    ),
  ).toEqual([...saved.map((s) => s.id), new URL(app.url).host]);
});

test("a paired local server remains second after old desktop launches, even without the rail", async ({
  app,
  second,
  page,
}) => {
  const ws = await app.workspace("Workshop");
  const paired = await linkComputer(second, await second.workspace("Warehouse"), "member");
  const id = "localhost:49002";
  const old = { id, url: "http://" + id, token: app.token, name: "This computer" };
  await desktopComputers(page, app, ws, [old, paired]);
  await page.addInitScript(() => Object.defineProperty(navigator, "platform", { value: "MacIntel" }));
  await page.setViewportSize({ width: 1320, height: 650 });
  await page.goto(desktop + "/chat/new");
  const rail = page.getByRole("navigation", { name: "Computers", exact: true });
  await expect(rail.getByRole("button")).toHaveCount(2);
  await expect(rail.getByRole("button").nth(1)).toHaveAttribute("aria-keyshortcuts", "Control+Meta+2");
  expect((await rail.getByRole("button").first().boundingBox())!.y).toBeGreaterThanOrEqual(40);
  const switcher = page.getByRole("button", { name: /All computers/ });
  await expect(switcher).toHaveCount(1);
  await expect(page.getByRole("main").getByRole("button", { name: /All computers/ })).toHaveCount(0);
  await page.setViewportSize({ width: 900, height: 620 });
  await expect(rail).toHaveCount(0);
  await switcher.press("Enter");
  const chooser = page.getByRole("dialog", { name: "Agents on all computers" });
  await expect(chooser.getByRole("region", { name: paired.id, exact: true })).toBeVisible();
  await expect(chooser).not.toContainText(old.id);
  await page.keyboard.press("Escape");
  await expect(switcher).toBeFocused();
  await page.setViewportSize({ width: 390, height: 610 });
  await expect(switcher).toHaveCount(1);
  await switcher.press("Enter");
  await expect(chooser).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(switcher).toBeFocused();
  await page.setViewportSize({ width: 900, height: 620 });
  await page.keyboard.press("Control+Meta+2");
  await expect(page.getByRole("button", { name: "Workspace: Warehouse" })).toBeVisible();
  await expect(switcher).toContainText(paired.id);
  await page.getByRole("button", { name: "Back", exact: true }).click();
  await expect(page.getByRole("button", { name: "Workspace: Workshop" })).toBeVisible();
});
