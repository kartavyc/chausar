/**
 * A website made from a broker's records on the real engine: its words approved and changed, a photo
 * chosen, what the checks stop, and the handover as a folder in Files. The preview is the version's
 * own files in a frame that runs nothing. Invented broker; nothing is put online.
 */
import { mkdirSync } from "node:fs";
import { join } from "node:path";
import AxeBuilder from "@axe-core/playwright";
import type { Page } from "@playwright/test";
import { expect, KEYS, test } from "./fixtures";
import { picture } from "./pictures";

const shots = process.env.PICS;
async function look(page: Page, name: string) {
  await page.evaluate(() =>
    Promise.all(
      document
        .getAnimations()
        .filter((a) => a.effect?.getTiming().iterations !== Number.POSITIVE_INFINITY)
        .map((a) => a.finished.catch(() => {})),
    ),
  );
  const { violations } = await new AxeBuilder({ page }).withTags(["wcag2a", "wcag2aa", "wcag22aa"]).analyze();
  expect(
    violations.map((v) => `${v.id}: ${v.nodes.map((n) => n.target.join(" ")).join(" | ")}`),
    name,
  ).toEqual([]);
  if (shots) {
    mkdirSync(shots, { recursive: true });
    await page.screenshot({ path: join(shots, `${name}.png`) });
  }
}

/** Presses Tab until the named control has focus: the keyboard alone, as someone without a mouse. */
async function tabTo(page: Page, name: RegExp) {
  for (let i = 0; i < 80; i++) {
    await page.keyboard.press("Tab");
    const now = await page.evaluate(() => {
      const el = document.activeElement as HTMLElement | null;
      return (el?.getAttribute("aria-label") ?? el?.innerText ?? "").trim();
    });
    if (name.test(now)) return;
  }
  throw new Error(`Tab never reached ${name}`);
}

const reg = (n: string) => ({
  number: n,
  authority: "MahaRERA",
  website: "https://maharera.maharashtra.gov.in",
  checked_on: "2026-12-10",
});

async function seed(call: (op: string, input?: unknown, ws?: string) => Promise<unknown>, ws: string) {
  const front = await picture(call, ws, "Riverside front.png", 20);
  const hall = await picture(call, ws, "Riverside hall.png", 70);
  await call("sites.form_address", { address: "https://enquiries.godavari-homes.test" }, ws);
  const s = (await call(
    "sites.save",
    {
      title: "Godavari Homes",
      body: {
        business: {
          name: "Godavari Homes",
          phone: "+91 90000 55501",
          whatsapp: "+91 90000 55501",
          email: "enquiry@godavari-homes.test",
          office: "College Road",
          city: "Nashik",
          state: "Maharashtra",
          agent_registration: reg("A51700000882"),
        },
        languages: ["en", "hi"],
        design: { style: "courtyard", brand: "#7A3B1D" },
        home: ["hero", "featured", "about", "contact"],
        listings: [
          {
            id: "gangapur-2bhk",
            project: "Riverside Court",
            kind: "apartment",
            configuration: "2 BHK",
            carpet_sqft: 690,
            price: { minor: 640_000_000, currency: "INR" },
            locality: "Gangapur Road",
            city: "Nashik",
            status: "ready",
            registration: reg("P51700031204"),
            registration_required: true,
            photos: [{ asset_id: front, room: "exterior" }],
            amenities: ["lift", "parking"],
            featured: true,
          },
          {
            id: "pathardi-1bhk",
            project: "Pathardi Greens",
            kind: "apartment",
            configuration: "1 BHK",
            carpet_sqft: 430,
            price: { minor: 310_000_000, currency: "INR" },
            locality: "Pathardi",
            city: "Nashik",
            status: "new_launch",
            registration_required: true,
            amenities: ["parking"],
          },
        ],
        claims: [],
        form: { mode: "chausar", asks: ["budget", "visit"] },
        domain: "www.godavari-homes.test",
      },
    },
    ws,
  )) as { site: { id: string } };
  const texts = [
    ["home.headline", "en", "Flats in Nashik, each with its registration shown"],
    ["home.headline", "hi", "नाशिक में फ़्लैट, हर एक का रजिस्ट्रेशन साथ में"],
    [
      "home.intro",
      "en",
      "We help families buy flats on Gangapur Road. Each listing gives its RERA number, carpet area and price.",
    ],
    [
      "home.intro",
      "hi",
      "हम गंगापुर रोड पर परिवारों को फ़्लैट खरीदने में मदद करते हैं। हर लिस्टिंग पर RERA नंबर, कार्पेट एरिया और कीमत दी है।",
    ],
    [
      "about.body",
      "en",
      "Two people on College Road. We show you the registration page before you pay anything.",
    ],
    ["about.body", "hi", "कॉलेज रोड पर दो लोगों की टीम। कुछ भी देने से पहले हम रजिस्ट्रेशन का पेज दिखाते हैं।"],
  ].map(([key, lang, text]) => ({ key, lang, text }));
  await call("sites.texts_propose", { site_id: s.site.id, texts }, ws);
  return { id: s.site.id, hall };
}

test("a website is checked, changed and handed over from its screen", async ({ page, fresh: app }, info) => {
  test.setTimeout(150_000);
  await app.call("providers.connect", { id: "openai", key: KEYS.good });
  const ws = await app.workspace("Godavari Homes website");
  const { id } = await seed(app.call, ws);
  await page.setViewportSize({ width: 1440, height: 900 });
  await app.open(page, "/websites", ws);
  await page.getByRole("link", { name: /Godavari Homes/ }).click();
  await expect(page).toHaveURL(new RegExp(`/websites/${id}`));

  // The words wait for a person; a build before that stops at the checks.
  const record = page.getByRole("region", { name: "The site's record" });
  await expect(record.getByText("Waiting for you").first()).toBeVisible();
  await page.getByRole("button", { name: "Build", exact: true }).click();
  await expect(record.getByRole("region", { name: "Stop a handover" })).toBeVisible();
  await expect(record.getByText(/home\.headline in English is waiting for approval/)).toBeVisible();
  await expect(page.getByRole("button", { name: "Hand over", exact: true })).toHaveAttribute(
    "aria-disabled",
    "true",
  );

  // Approved with the keyboard alone.
  await record.getByRole("radio", { name: "Words" }).click();
  await tabTo(page, /^Approve all \d+ waiting$/);
  await page.keyboard.press("Enter");
  await expect(record.getByText(/^All \d+ needed texts are approved\./)).toBeVisible();
  await tabTo(page, /^Build$/);
  await page.keyboard.press("Enter");
  await expect(page.getByText("Version 2 built and passed the checks.", { exact: true })).toBeVisible({
    timeout: 20_000,
  });
  // One note about this site at a time: the newer took the older ones' place.
  await expect(page.getByText(/^\d+ approved$/)).toHaveCount(0);
  await expect(page.getByText(/^Version 1 built/)).toHaveCount(0);
  // With every needed text approved, one line says so instead of the long list.
  await expect(record.getByText(/^All \d+ needed texts are approved\./)).toBeVisible();

  // The site beside its record: the version's own pages, in a frame that runs nothing.
  const site = page.frameLocator('iframe[title^="The website"]');
  await expect(
    site.getByRole("heading", { name: "Flats in Nashik, each with its registration shown" }),
  ).toBeVisible({ timeout: 15_000 });
  await expect(site.getByText("P51700031204").first()).toBeVisible();
  await expect(site.getByText("Pathardi")).toHaveCount(0);
  expect(await page.locator('iframe[title^="The website"]').getAttribute("sandbox")).toBe(
    "allow-same-origin",
  );
  await look(page, "websites-site-1440");

  // Words changed and approved in one step, then built and seen.
  await record.getByRole("radio", { name: "Words" }).click();
  await record.getByRole("button", { name: "Show them" }).click();
  const headline = record
    .getByRole("listitem")
    .filter({ hasText: "Headline on the home page" })
    .filter({ hasText: "English" });
  await headline.getByRole("button", { name: "Change" }).click();
  await headline.getByRole("textbox").fill("Flats in Nashik with the RERA number on every one");
  await headline.getByRole("button", { name: "Save and approve" }).click();
  await expect(headline.getByText("Approved")).toBeVisible();

  // A second photo for the flat, from the library.
  await record.getByRole("radio", { name: "Pictures" }).click();
  await record
    .getByRole("region", { name: /Riverside Court/ })
    .getByRole("button", { name: "Choose photos" })
    .click();
  const pick = page.getByRole("dialog", { name: /Photos of Riverside Court/ });
  await pick.getByRole("checkbox", { name: "Riverside hall.png" }).click();
  await pick.getByRole("button", { name: "Done" }).click();
  await expect(record.getByText("Main photo", { exact: true })).toBeVisible();
  await expect(record.getByRole("combobox", { name: "What photo 2 shows" })).toBeVisible();
  await look(page, "websites-pictures-1440");

  await page.getByRole("button", { name: "Build", exact: true }).click();
  await expect(page.getByText("Version 3 built and passed the checks.", { exact: true })).toBeVisible({
    timeout: 20_000,
  });
  await expect(
    site.getByRole("heading", { name: "Flats in Nashik with the RERA number on every one" }),
  ).toBeVisible({ timeout: 15_000 });
  const saved = (await app.call("sites.get", { site_id: id }, ws)) as {
    site: { body: { listings: { photos: unknown[] }[] } };
  };
  expect(saved.site.body.listings[0]!.photos).toHaveLength(2);

  // In Hindi, the same page in its other language.
  await page.getByRole("radio", { name: "Hindi" }).click();
  await expect(site.getByRole("heading", { name: "नाशिक में फ़्लैट, हर एक का रजिस्ट्रेशन साथ में" })).toBeVisible();

  // Handed over: a folder in Files and the zip.
  await page.getByRole("button", { name: "Hand over", exact: true }).click();
  const done = page.getByRole("dialog", { name: "Version 3 handed over" });
  await expect(done.getByText("Websites/godavari-homes/v3")).toBeVisible();
  await expect(done.getByRole("button", { name: "Download the zip" })).toBeVisible();
  await look(page, "websites-handed-over-1440");
  await done.getByRole("button", { name: "Close" }).first().click();
  const files = (await app.call("files.list", { path: "Websites/godavari-homes/v3/site" }, ws)) as unknown;
  expect(JSON.stringify(files)).toContain("index.html");

  // The checks, and the phone.
  await record.getByRole("radio", { name: "Checks" }).click();
  await expect(record.getByText("Version 3 passed every check that stops a handover.")).toBeVisible();
  await look(page, "websites-checks-1440");
  await page.setViewportSize({ width: 390, height: 844 });
  await page.getByRole("radio", { name: "Phone" }).click();
  // A handover in another workspace must never crowd the emergency stop
  // behind the website preview controls, even on a narrow screen.
  const peer = await app.workspace("Other design desk");
  await app.call("computer.hand_over", { reason: "Private step in the other workspace" }, peer);
  const stop = page.getByRole("button", { name: "Stop computer control in every workspace" });
  await expect(stop).toBeVisible();
  await expect(stop).toBeInViewport({ ratio: 1 });
  await expect(page.getByText("Private step in the other workspace")).toHaveCount(0);
  await stop.click({ trial: true });
  await page.screenshot({ path: info.outputPath("stop-control.png") });
  await look(page, "websites-checks-390");
  await stop.click();
  await expect(stop).toHaveCount(0);
  await record.scrollIntoViewIfNeeded();
  await look(page, "websites-record-390");
});

test("the websites screen reads in Hindi", async ({ page, app }) => {
  test.setTimeout(90_000);
  const ws = await app.workspace("Godavari Homes in Hindi");
  const { id } = await seed(app.call, ws);
  await app.call("sites.texts_decide", { site_id: id, approve: true }, ws);
  await app.call("sites.build", { site_id: id }, ws);
  await app.open(page, `/websites/${id}`, ws);
  await page.evaluate(() => {
    const prefs = JSON.parse(localStorage.getItem("chausar.prefs") ?? "{}");
    localStorage.setItem("chausar.prefs", JSON.stringify({ ...prefs, language: "hi" }));
  });
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.reload();
  await expect(page.getByRole("button", { name: "सौंपें", exact: true })).toBeVisible();
  await expect(page.getByText("सौंपने के लिए तैयार")).toBeVisible();
  await look(page, "websites-hi-1440");
  await page.setViewportSize({ width: 390, height: 844 });
  await look(page, "websites-hi-390");
});
