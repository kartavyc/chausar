import type { Pairing } from "../../src/contracts";
import { desktopComputers, linkComputer } from "./computers";
import { expect, test } from "./fixtures";

const desktop = "http://tauri.localhost";

for (const copy of [
  {
    language: "en",
    navName: "Main",
    workspaceLabel: "Workspace",
    workspaceExport: "Export local workspace data",
    workspaceHint:
      "Includes chats, records, files and pictures. Keys and passwords stay on this computer. Review before downloading.",
    diagnosticsExport: "Export privacy-safe diagnostics",
    diagnosticsHint:
      "Version, database and failed jobs only. No chats, files, logs or personal data. Review before downloading.",
    takeAlongHeading: "Take one workspace with you",
    exportIt: "Export it",
    diagnosticsHeading: "Diagnostics",
    reviewDiagnostics: "Review diagnostics",
    exportDiagnostics: "Export diagnostics",
  },
  {
    language: "hi",
    navName: "मुख्य",
    workspaceLabel: "कार्यक्षेत्र",
    workspaceExport: "स्थानीय कार्यक्षेत्र डेटा निर्यात करें",
    workspaceHint:
      "इसमें चैट, रिकॉर्ड, फ़ाइलें और तस्वीरें शामिल हैं। कुंजियाँ और पासवर्ड इसी कंप्यूटर पर रहते हैं। डाउनलोड करने से पहले जाँचें।",
    diagnosticsExport: "गोपनीयता-सुरक्षित जाँच रिपोर्ट निर्यात करें",
    diagnosticsHint:
      "केवल वर्ज़न, डेटाबेस और असफल काम। चैट, फ़ाइलें, लॉग या निजी डेटा शामिल नहीं हैं। डाउनलोड करने से पहले जाँचें।",
    takeAlongHeading: "एक कार्यक्षेत्र साथ ले जाएँ",
    exportIt: "फ़ाइल बनाएँ",
    diagnosticsHeading: "जाँच रिपोर्ट",
    reviewDiagnostics: "जाँच रिपोर्ट देखें",
    exportDiagnostics: "जाँच रिपोर्ट निर्यात करें",
  },
] as const) {
  test(`desktop account menu opens trusted workspace export and diagnostics review surfaces in ${copy.language} without automatic downloads`, async ({
    app,
    page,
  }) => {
    const wsName = `Paper archive (${copy.language})`;
    const ws = await app.workspace(wsName);
    await desktopComputers(page, app, ws, []);
    await page.setViewportSize({ width: 1440, height: 960 });
    await page.addInitScript((prefs) => localStorage.setItem("chausar.prefs", JSON.stringify(prefs)), {
      language: copy.language,
      sidebar: "open",
      lookedAround: [ws],
    });

    let downloads = 0;
    page.on("download", () => {
      downloads += 1;
    });

    await page.goto(desktop + "/agents");
    const nav = page.getByRole("navigation", { name: copy.navName, exact: true });
    const main = page.getByRole("main");
    const menuButton = nav.getByRole("button", { name: `${copy.workspaceLabel}: ${wsName}`, exact: true });

    await menuButton.click();
    const workspaceItem = page.getByRole("menuitem", { name: copy.workspaceExport });
    await expect(workspaceItem).toBeVisible();
    await expect(workspaceItem).toContainText(copy.workspaceHint);
    const diagnosticsItem = page.getByRole("menuitem", { name: copy.diagnosticsExport });
    await expect(diagnosticsItem).toBeVisible();
    await expect(diagnosticsItem).toContainText(copy.diagnosticsHint);

    await workspaceItem.click();
    await expect(page).toHaveURL(desktop + "/settings/data");
    await expect(main.getByRole("heading", { name: copy.takeAlongHeading, exact: true })).toBeVisible();
    await expect(main.getByRole("button", { name: copy.exportIt, exact: true })).toBeVisible();
    expect(downloads).toBe(0);

    await menuButton.click();
    await page.getByRole("menuitem", { name: copy.diagnosticsExport }).click();
    await expect(page).toHaveURL(desktop + "/settings/privacy");
    await expect(main.getByRole("heading", { name: copy.diagnosticsHeading, exact: true })).toBeVisible();
    await expect(main.getByRole("button", { name: copy.exportDiagnostics, exact: true })).toHaveCount(0);
    await main.getByRole("button", { name: copy.reviewDiagnostics, exact: true }).click();
    await expect(main.getByRole("button", { name: copy.exportDiagnostics, exact: true })).toBeVisible();
    expect(downloads).toBe(0);
  });
}

for (const role of ["member", "viewer"] as const) {
  test(`desktop account menu and settings deny export access on a remote ${role} connection`, async ({
    app,
    second,
    page,
  }) => {
    const localName = `Local archive (${role})`;
    const sharedName = `Shared studio (${role})`;
    const local = await app.workspace(localName);
    const shared = await second.workspace(sharedName);
    const remote = await linkComputer(second, shared, role);

    await desktopComputers(page, app, local, [remote]);
    await page.setViewportSize({ width: 1440, height: 960 });
    await page.addInitScript((prefs) => localStorage.setItem("chausar.prefs", JSON.stringify(prefs)), {
      language: "en",
      sidebar: "open",
      lookedAround: [local],
    });
    await page.goto(desktop + "/agents");

    const nav = page.getByRole("navigation", { name: "Main", exact: true });
    const main = page.getByRole("main");
    await nav.getByRole("button", { name: `Workspace: ${localName}`, exact: true }).click();
    await expect(page.getByRole("menuitem", { name: "Export local workspace data" })).toBeVisible();
    await expect(page.getByRole("menuitem", { name: "Export privacy-safe diagnostics" })).toBeVisible();
    await page.keyboard.press("Escape");

    const computers = page.getByRole("navigation", { name: "Computers", exact: true });
    const teammate = computers
      .getByRole("button", { name: remote.id, exact: true })
      .or(computers.getByRole("button", { name: `${remote.id}, unread messages`, exact: true }));
    await teammate.click();
    await expect(teammate).toHaveAttribute("aria-pressed", "true");
    await expect(nav.getByText(remote.id, { exact: true })).toBeVisible();
    await expect(nav.getByRole("link", { name: "AI usage", exact: true })).toHaveCount(0);

    const remoteMenu = nav.getByRole("button", { name: `Workspace: ${sharedName}`, exact: true });
    await expect(remoteMenu).toBeVisible();
    await remoteMenu.click();
    await expect(page.getByRole("menuitem", { name: "Server access and sign out" })).toBeVisible();
    await expect(page.getByRole("menuitem", { name: "Export local workspace data" })).toHaveCount(0);
    await expect(page.getByRole("menuitem", { name: "Export workspace data" })).toHaveCount(0);
    await expect(page.getByRole("menuitem", { name: "Export privacy-safe diagnostics" })).toHaveCount(0);
    await page.keyboard.press("Escape");

    await nav.getByRole("link", { name: "Settings", exact: true }).click();
    const settingsNav = page.getByRole("navigation", { name: "Settings", exact: true });
    await settingsNav.getByRole("link", { name: "Backup and data", exact: true }).click();
    await expect(teammate).toHaveAttribute("aria-pressed", "true");
    await expect(main.getByText("Only the owner can see and bring back backups.")).toBeVisible();
    await expect(main.getByRole("button", { name: "Export it" })).toHaveCount(0);
    await expect(main.getByRole("button", { name: "Review diagnostics" })).toHaveCount(0);
    await expect(main.getByRole("button", { name: "Export diagnostics" })).toHaveCount(0);

    if (role === "member")
      await settingsNav.getByRole("button", { name: "Privacy and access", exact: true }).click();
    await settingsNav.getByRole("link", { name: "Privacy", exact: true }).click();
    await expect(teammate).toHaveAttribute("aria-pressed", "true");
    await expect(main.getByRole("switch", { name: /Show chat excerpts/ })).toBeVisible();
    await expect(main.getByRole("button", { name: "Review diagnostics" })).toHaveCount(0);
    await expect(main.getByRole("button", { name: "Export diagnostics" })).toHaveCount(0);
  });
}

test("desktop account menu distinguishes a remote paired owner from local exports", async ({
  app,
  second,
  page,
}) => {
  const local = await app.workspace("Local studio");
  await second.workspace("Remote studio");
  const { code } = (await second.call("devices.pair_start", { role: "owner", every: true })) as Pairing;
  const paired = await fetch(second.url + "/api/pair", {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ code, name: "Desk" }),
  });
  expect(paired.ok).toBe(true);
  const { ok } = (await paired.json()) as { ok: { token: string } };
  const host = new URL(second.url).host;
  const remoteOwner = { id: host, name: host, url: second.url, token: ok.token };

  await desktopComputers(page, app, local, [remoteOwner]);
  await page.setViewportSize({ width: 1440, height: 960 });
  await page.addInitScript((prefs) => localStorage.setItem("chausar.prefs", JSON.stringify(prefs)), {
    language: "en",
    sidebar: "open",
    lookedAround: [app.url, second.url],
  });

  let downloads = 0;
  page.on("download", () => {
    downloads += 1;
  });

  await page.goto(desktop + "/agents");
  const computers = page.getByRole("navigation", { name: "Computers", exact: true });
  const remoteButton = computers
    .getByRole("button", { name: remoteOwner.id, exact: true })
    .or(computers.getByRole("button", { name: `${remoteOwner.id}, unread messages`, exact: true }));
  await remoteButton.click();
  await expect(remoteButton).toHaveAttribute("aria-pressed", "true");

  const nav = page.getByRole("navigation", { name: "Main", exact: true });
  const main = page.getByRole("main");
  await expect(nav.getByText(remoteOwner.id, { exact: true })).toBeVisible();

  const remoteMenu = nav.getByRole("button", { name: /^Workspace:/ });
  await remoteMenu.click();
  await expect(page.getByRole("menuitem", { name: "Server access and sign out" })).toBeVisible();
  await expect(page.getByRole("menuitem", { name: "Export local workspace data" })).toHaveCount(0);

  const workspaceItem = page.getByRole("menuitem", { name: "Export workspace data" });
  await expect(workspaceItem).toBeVisible();
  await expect(workspaceItem).toContainText(
    "Includes chats, records, files and pictures from this server. Keys and passwords stay there. Review before downloading.",
  );
  const diagnosticsItem = page.getByRole("menuitem", { name: "Export privacy-safe diagnostics" });
  await expect(diagnosticsItem).toBeVisible();
  await expect(diagnosticsItem).toContainText(
    "Server version, database and failed jobs only. No chats, files, logs or personal data. Review before downloading.",
  );

  await workspaceItem.click();
  await expect(page).toHaveURL(desktop + "/settings/data");
  await expect(main.getByRole("heading", { name: "Take one workspace with you", exact: true })).toBeVisible();
  await expect(main.getByRole("button", { name: "Export it", exact: true })).toBeVisible();
  expect(downloads).toBe(0);

  await remoteMenu.click();
  await page.getByRole("menuitem", { name: "Export privacy-safe diagnostics" }).click();
  await expect(page).toHaveURL(desktop + "/settings/privacy");
  await expect(main.getByRole("button", { name: "Review diagnostics", exact: true })).toBeVisible();
  await expect(main.getByRole("button", { name: "Export diagnostics", exact: true })).toHaveCount(0);
  expect(downloads).toBe(0);
});
