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
    await page.goto("http://tauri.localhost/agents");
    const main = page.getByRole("navigation", { name: nav, exact: true });
    const pages = ["usage", "billing", "servers"];
    const first = main.getByRole("link", { name: labels[0], exact: true });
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
      if (index < labels.length - 1) await page.keyboard.press("Tab");
    }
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
  { path: "/routines", en: "Routines", hi: "नियमित काम", more: true },
  { path: "/workflows", en: "Workflows", hi: "वर्कफ़्लो" },
  { path: "/files", en: "Files", hi: "फ़ाइलें" },
  { path: "/customers", en: "Customers", hi: "ग्राहक", more: true },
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
    more: "More in Run",
    moreMenu: "Run",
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
    more: "और",
    moreMenu: "और",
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
    const more = page.getByRole("menu", { name: layout.moreMenu, exact: true });
    const workspaceChoice = (name: string) => page.getByRole("menuitemcheckbox", { name, exact: true });
    await workspaceButton(otherName).press("Enter");
    await workspaceChoice(localName).press("Enter");
    await expect(workspaceButton(localName)).toBeVisible();

    for (const route of destinations) {
      const label = route[language];
      await test.step(`Open ${route.path} from the sidebar`, async () => {
        if (route.more) {
          await overflow.press("Enter");
          await more.getByRole("menuitem", { name: label, exact: true }).press("Enter");
        } else {
          await expect(link(label)).toHaveAttribute("href", route.path);
          await link(label).press("Enter");
        }
        await expect(page).toHaveURL(desktop + route.path);
        await expect(heading(label)).toBeVisible();
        await expect(link(label)).toHaveAttribute("aria-current", "page");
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
    if (role === "viewer") {
      await overflow.press("Enter");
      await expect(more).toBeVisible();
      for (const name of ["काम", "नियमित काम", "वर्कफ़्लो", "फ़ाइलें", "इनबॉक्स", "डैशबोर्ड", "बाज़ार"]) {
        await expect(link(name)).toHaveCount(0);
        await expect(more.getByRole("menuitem", { name, exact: true })).toHaveCount(0);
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
