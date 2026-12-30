// Invented listings only. The publication and visitor both use this test's loopback engine.
import { expect, test, type Stage } from "./fixtures";
import { picture } from "./pictures";
import AxeBuilder from "@axe-core/playwright";

async function site(app: Stage, ws: string) {
  const photo = await picture(app.call, ws, "House.png", 13);
  const saved = (await app.call(
    "sites.save",
    {
      title: "Lotus Homes",
      body: {
        business: {
          name: "Lotus Homes",
          phone: "+91 90000 55501",
          office: "College Road",
          city: "Nashik",
          state: "Maharashtra",
        },
        languages: ["en"],
        design: { style: "courtyard", brand: "#7A3B1D" },
        home: ["hero", "featured", "contact"],
        listings: [
          {
            id: "garden",
            project: "Garden Court",
            kind: "apartment",
            configuration: "2 BHK",
            carpet_sqft: 680,
            locality: "College Road",
            city: "Nashik",
            status: "ready",
            registration: {
              number: "P51700031204",
              authority: "MahaRERA",
              website: "https://reg.example.test",
              checked_on: "2026-12-10",
            },
            registration_required: true,
            photos: [{ asset_id: photo, room: "exterior" }],
            featured: true,
          },
        ],
        form: { mode: "chausar" },
      },
    },
    ws,
  )) as { site: { id: string } };
  const site_id = saved.site.id;
  await app.call(
    "sites.texts_propose",
    {
      site_id,
      texts: [
        { key: "home.headline", lang: "en", text: "Homes near College Road" },
        {
          key: "home.intro",
          lang: "en",
          text: "Explore homes in Nashik with their registration and floor area.",
        },
      ],
    },
    ws,
  );
  await app.call("sites.texts_decide", { site_id, approve: true }, ws);
  return site_id;
}

test("a checked website gets an isolated link only after review and the owner can replace or stop it", async ({
  app,
  page,
  browser,
}, info) => {
  test.setTimeout(90_000);
  const ws = await app.workspace("Sites on this computer");
  const site_id = await site(app, ws);
  const status = () =>
    app.call("sites.publication", { site_id }, ws) as Promise<{
      live: null | { n: number };
      revision: string;
    }>;
  await page.addInitScript(() => {
    let text = "";
    Object.defineProperty(navigator, "clipboard", {
      value: {
        writeText: async (value: string) => {
          text = value;
        },
        readText: async () => text,
      },
    });
  });
  await page.setViewportSize({ width: 1340, height: 850 });
  await app.open(page, "/websites/" + site_id, ws);
  await page.getByRole("button", { name: "Website link" }).click();
  const panel = page.getByRole("region", { name: "Website link" });
  await expect(panel.getByText(/works only on this computer/)).toBeVisible();
  await panel.getByRole("button", { name: "Build for link" }).click();
  await panel.getByRole("button", { name: "Review version 1" }).click();
  const review = page.getByRole("dialog", { name: "Publish version 1?" });
  await expect(review.getByText(/pages with contact links/)).toBeVisible();
  await review.getByRole("button", { name: "Cancel" }).click();
  expect((await status()).live).toBeFalsy();
  await panel.getByRole("button", { name: "Review version 1" }).click();
  await review.getByRole("button", { name: "Publish website" }).click();
  await expect(panel.getByText("Version 1 published")).toBeVisible();
  expect((await status()).live?.n).toEqual(1);
  await panel.getByRole("button", { name: "Change website limit" }).click();
  const limit = page.getByRole("dialog", { name: "Change website limit" });
  const input = limit.getByRole("textbox", { name: "Published websites across all workspaces" });
  await input.fill("-1");
  await expect(limit.getByRole("button", { name: "Save limit" })).toBeDisabled();
  await input.fill("1");
  await limit.getByRole("button", { name: "Save limit" }).click();
  await expect(panel).toContainText("Website limit for this server is 1.");
  await page.screenshot({ path: info.outputPath("published.png") });
  await panel.getByRole("button", { name: "Copy link" }).click();
  await expect(panel.getByRole("button", { name: "Link copied" })).toBeVisible();
  const address = await page.evaluate(() => navigator.clipboard.readText());
  expect(new URL(address).origin).toEqual(new URL(app.url).origin);
  const visitor = await browser.newPage();
  await visitor.route("**/*", (r) =>
    new URL(r.request().url()).origin === new URL(app.url).origin ? r.continue() : r.abort(),
  );
  const loaded = await visitor.goto(address);
  expect(loaded?.status()).toBe(200);
  await expect(visitor.getByRole("heading", { name: "Homes near College Road" })).toBeVisible();
  await expect(visitor.locator("form")).toHaveCount(0);
  await expect(visitor.getByText("Send an enquiry")).toHaveCount(0);
  await expect(visitor.locator('a[href="tel:+919000055501"]').first()).toBeVisible();
  await expect.poll(() => visitor.evaluate(() => document.styleSheets.length)).toBeGreaterThan(0);
  await expect
    .poll(() => visitor.evaluate(() => Array.from(document.images).some((i) => i.naturalWidth > 0)))
    .toBeTruthy();
  expect(
    await visitor.evaluate(() => {
      try {
        localStorage.getItem("key");
        return false;
      } catch {
        return true;
      }
    }),
  ).toBeTruthy();
  await visitor.locator('a[href="listings/garden.html"]').click();
  await expect(visitor).toHaveURL(/listings\/garden\.html/);
  await page.setViewportSize({ width: 390, height: 844 });
  const frame = page.locator('iframe[title^="The website"]');
  const tabs = page.getByRole("radio", { name: "Versions" });
  await panel.scrollIntoViewIfNeeded();
  const previewBox = await frame.boundingBox();
  const tabBox = await tabs.boundingBox();
  expect(previewBox!.y + previewBox!.height).toBeLessThanOrEqual(tabBox!.y);
  await page.screenshot({ path: info.outputPath("mobile.png"), animations: "disabled" });
  await panel.getByRole("button", { name: "Build for link" }).click();
  await panel.getByRole("button", { name: "Review version 2" }).click();
  const replace = page.getByRole("dialog", { name: "Publish version 2?" });
  await expect(replace.getByText(/link to version 1 will stop working/)).toBeVisible();
  await page.screenshot({ path: info.outputPath("replace.png"), animations: "disabled" });
  expect(
    (await new AxeBuilder({ page }).withTags(["wcag2a", "wcag2aa", "wcag22aa"]).analyze()).violations.map(
      (v) => v.id,
    ),
  ).toEqual([]);
  await replace.getByRole("button", { name: "Replace link" }).click();
  await expect(panel.getByText("Version 2 published")).toBeVisible();
  expect((await visitor.goto(address))?.status()).toBe(404);
  await panel.getByRole("button", { name: "Copy link" }).click();
  await expect(panel.getByRole("button", { name: "Link copied" })).toBeVisible();
  const current = await page.evaluate(() => navigator.clipboard.readText());
  expect(current).not.toEqual(address);
  expect((await visitor.goto(current))?.status()).toBe(200);
  await panel.getByRole("button", { name: "Take offline" }).click();
  await page.getByRole("button", { name: "Take offline", exact: true }).last().click();
  await expect(panel.getByText("No published version")).toBeVisible();
  expect((await visitor.goto(current))?.status()).toBe(404);
  await visitor.close();
});
