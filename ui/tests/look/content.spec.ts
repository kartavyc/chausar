/**
 * Photographs the content studio on an invented estate agency, at 1440 and 390 wide, light in
 * English and dark in Hindi, and prints what axe finds. Everything is made through the engine's own
 * operations from pictures drawn here. Look at every picture.
 *
 *   npx vite build && OUT=../docs/verification/content/studio \
 *     CHAUSAR_FFMPEG=$PWD/../tools-local/ffmpeg/bin/ffmpeg \
 *     npx playwright test -c tests/look/playwright.config.ts content.spec.ts
 *
 * Video frames need FFmpeg; name it, as the engine in a test does not always find the checkout's.
 */
import { appendFileSync, mkdirSync, mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import AxeBuilder from "@axe-core/playwright";
import { type Page, expect, test } from "@playwright/test";
import { KEYS, StandInAi } from "../e2e/ai";
import { picture, png } from "../e2e/pictures";
import { type World, startEngine } from "../e2e/engine";

const out = process.env.OUT ?? new URL("../../test-results/content", import.meta.url).pathname;
const ui = process.env.CHAUSAR_UI ?? new URL("../../dist", import.meta.url).pathname;
const PORT = Number(process.env.CHAUSAR_E2E_PORT ?? 4810) + 40;
const widths = [
  [1440, 900],
  [390, 844],
] as const;

test.describe.configure({ mode: "serial" });

let world: World;
let ai: StandInAi;
let ws: string;
let design: string;
let approved: string;
let campaign: string;
let edited: string;
let video: string;
let walk: string;
const bare = mkdtempSync(join(tmpdir(), "chausar-bare-"));

type Call = (op: string, input?: unknown, ws?: string) => Promise<unknown>;

/** An estate agency with a few photos, a brand kit, one design being worked on and one approved. */
async function grow(call: Call) {
  const id = ((await call("workspaces.create", { name: "Mehta Homes", kind: "business" })) as { id: string })
    .id;
  const logo = await picture(call, id, "mehta-logo.png", 10);
  const flat = await picture(call, id, "baner-2bhk-living.png", 40);
  // A 360-degree photo is twice as wide as it is tall.
  const around = (
    (await call(
      "content.asset_import",
      {
        base64: png(640, 320, 90),
        name: "baner-2bhk-living-360.png",
        rights: { licence: "owned", uses: ["social", "ads", "web", "print"] },
      },
      id,
    )) as { asset: { id: string } }
  ).asset.id;
  await picture(call, id, "baner-2bhk-kitchen.png", 80);
  await picture(call, id, "wakad-3bhk-balcony.png", 120);
  await call(
    "content.brand_save",
    {
      kit: {
        name: "Mehta Homes",
        tagline: "Homes in Pune, honestly priced",
        website: "mehtahomes.example",
        handle: "@mehta.homes",
        voice: "Warm and plain. Say what the home has, never what it might become.",
        dos: ["Give the carpet area", "Name the locality"],
        donts: ["Promise prices will rise"],
        disclaimers: ["MahaRERA P52100000000"],
        colours: [
          { name: "Forest", hex: "#1f4d3a", role: "primary" },
          { name: "Sand", hex: "#efe6d6", role: "background" },
          { name: "Ink", hex: "#1a1a1a", role: "text" },
        ],
        fonts: [{ role: "heading", family: "Geist" }],
        logos: [{ name: "primary", asset_id: logo }],
      },
    },
    id,
  );
  const [brand] = (await call("content.brands", {}, id)) as { id: string }[];
  const templates = (await call("content.templates", {}, id)) as { id: string; slots: string[] }[];
  const tpl = templates.find((t) => t.slots.includes("photo")) ?? templates[0]!;
  const make = async (headline: string, title: string) =>
    (
      (await call(
        "content.design_from_template",
        {
          template: tpl.id,
          preset: "instagram_portrait",
          slots: {
            headline,
            subline: "2 BHK, 820 sq ft carpet, Baner",
            cta: "Call 98200 00000",
            photo: flat,
          },
          brand_id: brand!.id,
          title,
        },
        id,
      )) as { id: string }
    ).id;
  const d = await make("Two rooms near Baner hill", "Baner 2 BHK post");
  await call("content.render", { project_id: d, format: "png" }, id);
  const a = await make("Ready to move in, Wakad", "Wakad 3 BHK post");
  await call("content.render", { project_id: a, format: "png" }, id);
  await call("content.review", { id: a, action: "approve" }, id);
  const camp = (
    (await call(
      "content.project_save",
      {
        kind: "campaign",
        title: "Baner open house",
        brand_id: brand!.id,
        body: {
          brief: {
            goal: "Fill the open house on Sunday",
            audience: "Families renting in Baner",
            channels: ["instagram", "whatsapp"],
            start: "2026-12-19",
            end: "2026-12-20",
            asset_ids: [flat],
            must_say: ["MahaRERA P52100000000"],
          },
        },
      },
      id,
    )) as { id: string }
  ).id;
  await call("content.campaign_plan", { id: camp }, id);
  await call("content.campaign_produce", { project_id: camp }, id);
  const pic = (
    (await call(
      "content.image_edit",
      {
        asset_id: flat,
        title: "Baner living room, square",
        ops: [
          { op: "format", preset: "instagram_square", mode: "smart" },
          {
            op: "text",
            text: "Open house, Sunday",
            rect: { x: 0.06, y: 0.73, w: 0.88, h: 0.22 },
            style: { colour: "auto", background: "#000000AA", padding: 24, radius: 12 },
          },
        ],
        export: "png",
      },
      id,
    )) as { project: { id: string } }
  ).project.id;
  const kitchen = (
    (await call(
      "content.asset_import",
      {
        base64: png(320, 240, 80),
        name: "baner-2bhk-kitchen-2.png",
        rights: { licence: "owned", uses: ["social", "ads", "web", "print"] },
      },
      id,
    )) as { asset: { id: string } }
  ).asset.id;
  const video = (
    (await call(
      "content.video_create",
      {
        title: "Baner walk, reel",
        preset: "instagram_story",
        asset_ids: [flat, kitchen],
        seconds_per_picture: 3,
        crossfade_ms: 400,
      },
      id,
    )) as { id: string }
  ).id;
  await call(
    "content.captions_import",
    {
      project_id: video,
      text: "1\n00:00:00,000 --> 00:00:02,500\nTwo rooms near Baner hill\n\n2\n00:00:02,500 --> 00:00:05,000\nOpen house on Sunday\n",
      burn_in: true,
    },
    id,
  );
  const walk = (
    (await call(
      "content.project_save",
      {
        kind: "walkthrough",
        title: "2 BHK, Baner",
        body: {
          property: "2 BHK, Baner",
          area: "Baner",
          price: "Rs 95 lakh",
          rooms: [
            {
              id: "r1",
              name: "Living room",
              photos: [flat],
              panorama: around,
              hotspots: [{ to: "r2", yaw: 40, pitch: -5, label: null }],
            },
            { id: "r2", name: "Kitchen", photos: [kitchen] },
          ],
        },
      },
      id,
    )) as { id: string }
  ).id;
  return { id, design: d, approved: a, campaign: camp, picture: pic, video, walk };
}

test.beforeAll(async () => {
  test.setTimeout(300_000);
  mkdirSync(join(bare, "bin"), { recursive: true });
  mkdirSync(out, { recursive: true });
  world = await startEngine(PORT, { ui, env: { HOME: bare, PATH: "/usr/bin:/bin" } });
  // An AI is connected, as it would be for any owner past the first start; it is the stand-in.
  ai = new StandInAi(PORT + 1);
  await ai.start();
  await world.call("providers.connect", { id: "openai", base_url: ai.url, key: KEYS.good });
  const g = await grow(world.call.bind(world));
  ws = g.id;
  design = g.design;
  approved = g.approved;
  campaign = g.campaign;
  edited = g.picture;
  video = g.video;
  walk = g.walk;
  // Let the renders finish and the library make its previews.
  await new Promise((r) => setTimeout(r, 4000));
});

test.afterAll(async () => {
  await ai?.stop();
  world?.stop();
  rmSync(bare, { recursive: true, force: true });
});

for (const [language, colorScheme] of [
  ["en", "light"],
  ["hi", "dark"],
] as const)
  test(`content ${language} ${colorScheme}`, async ({ browser }) => {
    test.setTimeout(900_000);
    const ctx = await browser.newContext({
      timezoneId: "Asia/Kolkata",
      locale: "en-IN",
      colorScheme,
      reducedMotion: "reduce",
    });
    await ctx.addInitScript(
      ([host, ws, l]) => {
        localStorage.setItem("chausar.workspace", JSON.stringify({ [host!]: ws }));
        const prefs = JSON.parse(localStorage.getItem("chausar.prefs") ?? "{}") as object;
        localStorage.setItem("chausar.prefs", JSON.stringify({ ...prefs, language: l }));
      },
      [new URL(world.url).host, ws, language] as const,
    );
    const page = await ctx.newPage();
    await page.goto(`${world.url}/#token=${world.token}`);
    await expect(page.locator("main").first()).toBeVisible();
    const shoot = async (on: Page, name: string, wide: number) => {
      await on.waitForTimeout(500);
      const file = `${name}-${wide}-${colorScheme}-${language}`;
      await on.screenshot({ path: join(out, `${file}.png`) });
      expect.soft(await on.evaluate(() => document.body.scrollWidth), file).toBeLessThanOrEqual(wide);
      const { violations } = await new AxeBuilder({ page: on })
        .withTags(["wcag2a", "wcag2aa", "wcag22aa"])
        .analyze();
      appendFileSync(join(out, "axe.txt"), `${file}: ${violations.length} findings\n`);
      for (const v of violations)
        appendFileSync(
          join(out, "axe.txt"),
          `  ${v.id} (${v.impact}) ${v.nodes.map((n) => n.target.join(" ")).join(" | ")}\n`,
        );
    };
    const scene = async (name: string, path: string, act?: (on: Page) => Promise<void>) => {
      for (const [wide, high] of widths) {
        await page.setViewportSize({ width: wide, height: high });
        await page.goto(world.url + path);
        await expect(page.locator("main").first()).toBeVisible();
        await page.waitForTimeout(700);
        await act?.(page);
        await shoot(page, name, wide);
      }
    };

    await scene("library", "/content");
    await scene("projects", "/content?view=projects");
    await scene("brand-list", "/content?view=brand");
    await scene("brand-edit", "/content?view=brand", async (on) => {
      await on
        .getByRole("region", { name: /Brand kits|ब्रांड किट/ })
        .getByRole("button", { name: /Mehta Homes/ })
        .click();
    });
    await scene("design-new", "/content?view=projects", async (on) => {
      await on.getByRole("button", { name: /^(New|नया|नई)$/ }).click();
      await on.getByRole("menuitem", { name: /^(Design from a template|टेम्पलेट से डिज़ाइन)$/ }).click();
      await expect(on.getByRole("dialog")).toBeVisible();
    });
    await scene("design", `/content/projects/${design}`);
    await scene("design-changes", `/content/projects/${design}`, async (on) => {
      const send = on.getByRole("button", { name: /Send for review|समीक्षा के लिए भेजें/ });
      if (await send.isVisible()) await send.click();
      await on.getByRole("button", { name: /Ask for changes|बदलाव माँगें/ }).click();
    });
    await world.call("content.review", { id: design, action: "withdraw" }, ws);
    await scene("design-approved", `/content/projects/${approved}`, async (on) => {
      await on.getByRole("region", { name: /Files made from it|इससे बनी फ़ाइलें/ }).scrollIntoViewIfNeeded();
    });
    await scene("campaign", `/content/projects/${campaign}`);
    await scene("campaign-pieces", `/content/projects/${campaign}`, async (on) => {
      await on.getByRole("region", { name: /^(Pieces|हिस्से)$/ }).scrollIntoViewIfNeeded();
    });
    await scene("campaign-new", "/content?view=projects", async (on) => {
      await on.getByRole("button", { name: /^(New|नया|नई)$/ }).click();
      await on.getByRole("menuitem", { name: /^(Campaign|अभियान)$/ }).click();
      await expect(on.getByRole("dialog")).toBeVisible();
    });
    await scene("generate", "/content?view=generations", async (on) => {
      await on.getByRole("button", { name: /Make with AI|AI से बनवाएँ/ }).click();
      await expect(on.getByRole("dialog")).toBeVisible();
    });
    await scene("generate-voice", "/content?view=generations", async (on) => {
      await on.getByRole("button", { name: /Make with AI|AI से बनवाएँ/ }).click();
      const d = on.getByRole("dialog");
      await d.getByRole("radio", { name: /Voiceover|वॉइसओवर/ }).click();
      await d.getByRole("textbox").first().fill("Open house this Sunday in Baner.");
      await d.getByRole("button", { name: /See the price|कीमत देखें/ }).click();
      await expect(d.getByRole("status")).toBeVisible();
    });
    await scene("picture", `/content/projects/${edited}`);
    await scene("picture-text", `/content/projects/${edited}`, async (on) => {
      await on.getByRole("radio", { name: /^(Words|शब्द)$/ }).click();
      await on.getByRole("form", { name: /Add a change|बदलाव जोड़ें/ }).scrollIntoViewIfNeeded();
    });
    const frame = (on: Page) =>
      expect(on.getByRole("img", { name: /The video at|पर वीडियो/ })).toBeVisible({ timeout: 60_000 });
    await scene("video", `/content/projects/${video}`, frame);
    await scene("video-clip", `/content/projects/${video}`, async (on) => {
      await on.getByRole("button", { name: /^(Clip 1|क्लिप 1),/ }).click();
      await on.getByRole("form").first().scrollIntoViewIfNeeded();
    });
    await scene("video-captions", `/content/projects/${video}`, async (on) => {
      await on.getByRole("region", { name: /^(Captions|कैप्शन)$/ }).scrollIntoViewIfNeeded();
    });
    await scene("walkthrough", `/content/projects/${walk}`);
    await scene("walkthrough-around", `/content/projects/${walk}`, async (on) => {
      const look = on.getByRole("region", { name: /^(Looking around|चारों ओर देखना)$/ });
      await look
        .getByRole("button", { name: /Kitchen/ })
        .first()
        .focus();
      await look.scrollIntoViewIfNeeded();
    });
    await ctx.close();
  });
