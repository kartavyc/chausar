import { expect, test } from "./fixtures";
import type { Page } from "@playwright/test";
import { picture } from "./pictures";

/** Choose what to make from the New menu. */
async function make(page: Page, what: string) {
  await page.getByRole("button", { name: "New", exact: true }).click();
  await page.getByRole("menuitem", { name: what }).click();
}

test("a brand kit is made and saved from the screen", async ({ page, app }) => {
  const ws = await app.workspace("Mehta Homes brand");
  await picture(app.call, ws, "logo.png");
  await app.open(page, "/content?view=brand", ws);
  await page.getByRole("button", { name: "New brand kit" }).click();
  const form = page.getByRole("form", { name: "Brand kit" });
  await form.getByLabel("Name", { exact: true }).fill("Mehta Homes");
  await form.getByLabel("Tagline").fill("Homes in Pune");
  await form.getByRole("checkbox", { name: "logo.png" }).click();
  await form.getByRole("button", { name: "Add a colour" }).click();
  await form.getByLabel("How it sounds").fill("Warm and plain. No jargon.");
  await form.getByLabel("Never").fill("Promise prices will rise");
  await form.getByRole("button", { name: "Save the brand kit" }).click();
  await expect(
    page.getByRole("region", { name: "Brand kits" }).getByRole("button", { name: /Mehta Homes/ }),
  ).toBeVisible();
  const [b] = (await app.call("content.brands", {}, ws)) as { kit: Record<string, unknown> }[];
  expect(b?.kit).toMatchObject({
    name: "Mehta Homes",
    tagline: "Homes in Pune",
    voice: "Warm and plain. No jargon.",
    donts: ["Promise prices will rise"],
    logos: [{ name: "primary" }],
    colours: [{ role: "primary" }],
  });
});

test("a design from a template is changed, made into a file, and approved", async ({ page, app }) => {
  const ws = await app.workspace("Mehta Homes design");
  await picture(app.call, ws, "flat.png", 40);
  await app.open(page, "/content?view=projects", ws);
  await make(page, "Design from a template");
  const d = page.getByRole("dialog", { name: "New design" });
  await d.getByRole("combobox", { name: "Template" }).click();
  await page.getByRole("option").first().click();
  for (const field of await d.getByRole("textbox").all()) {
    if ((await field.inputValue()) === "" && (await field.getAttribute("aria-required")) === "true")
      await field.fill("Two rooms, Baner");
  }
  await d.getByLabel("Headline").fill("Two rooms in Baner");
  if (await d.getByRole("checkbox", { name: "flat.png" }).count())
    await d.getByRole("checkbox", { name: "flat.png" }).click();
  await d.getByRole("button", { name: "Make the design" }).click();
  await expect(page).toHaveURL(/\/content\/projects\/prj_/);

  const words = page.getByRole("form", { name: "Words and photo" });
  await words.getByLabel("Headline").fill("Two rooms near Baner hill");
  await words.getByRole("button", { name: "Save" }).click();
  await expect(page.getByText("Version 2").first()).toBeVisible();

  const files = page.getByRole("region", { name: "Files made from it" });
  const before = await files.getByRole("listitem").count();
  await page.getByRole("button", { name: "Make a file" }).click();
  await expect(files.getByRole("listitem")).toHaveCount(before + 1);
  await expect(files.getByText("Ready").filter({ visible: true }).first()).toBeVisible({ timeout: 20_000 });
  await expect(page.getByRole("img", { name: /Preview of/ })).toBeVisible();
  const review = page.getByRole("region", { name: "Review" });
  await review.getByRole("button", { name: "Send for review" }).click();
  await expect(review.getByText("Waiting for review")).toBeVisible();
  await review.getByRole("button", { name: "Approve" }).click();
  await expect(review.getByText("Approved", { exact: true })).toBeVisible();
  const id = new URL(page.url()).pathname.split("/").pop()!;
  const p = (await app.call("content.project_get", { id }, ws)) as {
    state: string;
    body: { slots: Record<string, string> };
  };
  expect(p.state).toBe("approved");
  expect(p.body.slots.headline).toBe("Two rooms near Baner hill");
});

test("a campaign goes from brief to plan, pieces, approval and its pack", async ({ page, app }) => {
  // Making the pieces renders each picture; a debug engine takes a while.
  test.setTimeout(120_000);
  const ws = await app.workspace("Mehta Homes campaign");
  await picture(app.call, ws, "baner-living.png", 40);
  await app.open(page, "/content?view=projects", ws);
  await make(page, "Campaign");
  const d = page.getByRole("dialog", { name: "New campaign" });
  await d.getByLabel("Name", { exact: true }).fill("Baner open house");
  await d.getByLabel("What it is for").fill("Fill the open house on Sunday");
  await d.getByLabel("Who it is for").fill("Families renting in Baner");
  await d.getByRole("checkbox", { name: "WhatsApp" }).click();
  await d.getByLabel("What must be said").fill("MahaRERA P52100000000");
  await d.getByRole("checkbox", { name: "baner-living.png" }).click();
  await d.getByRole("button", { name: "Start the campaign" }).click();
  await expect(page).toHaveURL(/\/content\/projects\/prj_/);

  await page.getByRole("button", { name: "Draft a plan" }).click();
  await expect(page.getByText("Walk through the home before you visit it.")).toBeVisible({ timeout: 20_000 });
  await expect(page.getByRole("region", { name: "Storyboard" }).getByRole("listitem")).toHaveCount(4);
  // One shot is changed without drafting the plan again.
  const board = page.getByRole("region", { name: "Storyboard" });
  await board.getByRole("button", { name: "Change shot 2" }).click();
  const shot = page.getByRole("dialog", { name: "Shot 2" });
  await shot.getByLabel("Words on screen").fill("Open kitchen, morning light");
  await shot.getByRole("button", { name: "Save" }).click();
  await expect(board.getByText("On screen: Open kitchen, morning light")).toBeVisible();
  await expect(board.getByRole("listitem")).toHaveCount(4);
  const pieces = page.getByRole("region", { name: "Campaign assets" });
  await expect(pieces.getByText("Announce the open house")).toBeVisible();

  await pieces.getByRole("button", { name: "Create assets" }).click();
  await expect(
    page.getByText("Creating campaign assets. Review each file when it’s ready.", { exact: true }),
  ).toBeVisible();
  // Each made size is named, with its state, and the next step is to review them.
  const sizes = pieces.getByRole("list", { name: "Sizes of Announce the open house" });
  await expect(
    sizes.getByRole("button", { name: "Instagram portrait post, 1080 by 1350 Draft" }),
  ).toBeVisible({
    timeout: 30_000,
  });
  await expect(sizes).toContainText("Draft");
  // Each size is drawn by a job; the page follows it until every one is done.
  await expect(pieces.getByRole("status", { name: "Being made" })).toHaveCount(0, { timeout: 60_000 });
  await expect(pieces).toContainText("Your edits and approvals stay in place.");
  await expect(pieces.getByRole("button", { name: "Refresh files" })).toBeVisible();

  // Approve the first piece in its own page, then make the pack.
  await pieces.getByRole("button", { name: "Review assets" }).click();
  await expect(page).toHaveURL(/\/content\/projects\/prj_/);
  await page.getByRole("region", { name: "Review" }).getByRole("button", { name: "Approve" }).click();
  await expect(
    page.getByRole("region", { name: "Review" }).getByText("Approved", { exact: true }),
  ).toBeVisible();
  await page.goBack();
  await expect(pieces.getByText("Approved").first()).toBeVisible();
  await page
    .getByRole("region", { name: "Campaign ZIP" })
    .getByRole("button", { name: "Create ZIP" })
    .click();
  const made = page.getByRole("region", { name: "Campaign ZIP" }).getByRole("status");
  await expect(made).toContainText("It is in the library as");
  await expect(made).toContainText("Left out:");
});

test("a generation shows its price before anything is made", async ({ page, app }) => {
  const ws = await app.workspace("Mehta Homes voice");
  await app.open(page, "/content?view=generations", ws);
  await page.getByRole("button", { name: "Make with AI" }).click();
  const d = page.getByRole("dialog", { name: "Make with AI" });
  // No picture provider is connected: a short list to connect one, what works without, and no form.
  await expect(d.getByText("Nothing that makes this is connected. Connect one to start.")).toBeVisible();
  await expect(d.getByRole("button", { name: "Connect" }).first()).toBeVisible();
  await expect(d).toContainText("Without one you can still make designs from templates");
  await expect(d.getByRole("textbox")).toHaveCount(0);
  await expect(d.getByRole("button", { name: "See the price" })).toHaveCount(0);
  // This computer's own voice is free.
  await d.getByRole("radio", { name: "Voiceover" }).click();
  await d.getByLabel("The words to say").fill("Open house this Sunday in Baner.");
  await d.getByRole("button", { name: "See the price" }).click();
  await expect(d.getByRole("status")).toContainText("Free. It is made on this computer.");
  await d.getByRole("button", { name: "Make it" }).click();
  await expect(page.getByText("Open house this Sunday in Baner.")).toBeVisible();
  // It is made by a job; the row follows it to the end, and the voiceover lands in the library.
  await expect
    .poll(async () => ((await app.call("content.generations", {}, ws)) as { state: string }[])[0]?.state, {
      timeout: 30_000,
    })
    .toBe("done");
  const made = (await app.call("content.assets", { generated: true }, ws)) as { assets: { kind: string }[] };
  expect(made.assets.map((a) => a.kind)).toEqual(["audio"]);
  await expect(page.getByRole("listitem").filter({ hasText: "Open house this Sunday" })).toContainText(
    "Done",
  );
});

test("a photo is cropped and given words, and the original stays as it was", async ({ page, app }) => {
  test.setTimeout(90_000);
  const ws = await app.workspace("Mehta Homes picture");
  const source = await picture(app.call, ws, "kitchen.png", 80);
  await app.open(page, "/content", ws);
  await page.getByRole("button", { name: "Edit kitchen.png" }).click();
  await expect(page).toHaveURL(/\/content\/projects\/prj_/);

  const add = page.getByRole("form", { name: "Add a change" });
  await add.getByLabel("Width, %").fill("120");
  await expect(add.getByRole("button", { name: "Add and save" })).toHaveAttribute("aria-disabled", "true");
  await add.getByLabel("Width, %").fill("60");
  await add.getByLabel("Height, %").fill("80");
  await add.getByRole("button", { name: "Add and save" }).click();
  await expect(page.getByText("Cropped to 60% by 80%")).toBeVisible();

  await add.getByRole("radio", { name: "Words" }).click();
  await add.getByRole("textbox", { name: "Words" }).fill("Open house, Sunday");
  await add.getByRole("button", { name: "Add and save" }).click();
  await expect(page.getByText("Words: Open house, Sunday")).toBeVisible();

  // Taking the background away needs a model that is not here; it says so and fetches nothing by itself.
  await add.getByRole("radio", { name: "Background" }).click();
  await expect(add.getByText(/which is not on this computer yet/)).toBeVisible();

  // Take the crop out again.
  const crop = page.getByRole("listitem").filter({ hasText: "Cropped to" });
  await crop.getByRole("button", { name: "Take out" }).click();
  await expect(page.getByText("Cropped to 60% by 80%")).toBeHidden();
  const id = new URL(page.url()).pathname.split("/").pop()!;
  const p = (await app.call("content.project_get", { id }, ws)) as {
    body: { source: string; steps: { op: string }[] };
  };
  expect(p.body.source).toBe(source);
  expect(p.body.steps.map((s) => s.op)).toEqual(["text"]);
  const original = (await app.call("content.asset_get", { id: source }, ws)) as { asset: { width: number } };
  expect(original.asset.width).toBe(320);
});

test("the studio works from the keyboard", async ({ page, app }) => {
  const ws = await app.workspace("Mehta Homes keys");
  await app.open(page, "/content?view=brand", ws);
  await page.getByRole("button", { name: "New brand kit" }).focus();
  await page.keyboard.press("Enter");
  const form = page.getByRole("form", { name: "Brand kit" });
  await form.getByLabel("Name", { exact: true }).focus();
  await page.keyboard.type("Keys Homes");
  await form.getByRole("button", { name: "Save the brand kit" }).focus();
  await page.keyboard.press("Enter");
  const row = page.getByRole("region", { name: "Brand kits" }).getByRole("button", { name: /Keys Homes/ });
  await expect(row).toBeVisible();
  await page.goto(page.url().replace("view=brand", "view=projects"));
  await page.getByRole("button", { name: "New", exact: true }).focus();
  await page.keyboard.press("Enter");
  await expect(page.getByRole("menuitem", { name: "Design from a template" })).toBeFocused();
  await page.keyboard.press("Enter");
  await expect(page.getByRole("dialog", { name: "New design" })).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(page.getByRole("dialog")).toBeHidden();
  await expect(page.getByRole("button", { name: "New", exact: true })).toBeFocused();
});

test("a video is cut on its timeline and given captions", async ({ page, app }) => {
  test.setTimeout(120_000);
  const ws = await app.workspace("Mehta Homes video");
  await picture(app.call, ws, "hall.png", 20);
  await picture(app.call, ws, "bedroom.png", 100);
  await app.open(page, "/content?view=projects", ws);
  await make(page, "Video editor");
  const d = page.getByRole("dialog", { name: "New video" });
  await d.getByLabel("Name", { exact: true }).fill("Baner walk");
  await d.getByRole("checkbox", { name: "hall.png" }).click();
  await d.getByRole("checkbox", { name: "bedroom.png" }).click();
  await d.getByRole("button", { name: "Make the video" }).click();
  await expect(page).toHaveURL(/\/content\/projects\/prj_/);
  await expect(page.getByRole("img", { name: /The video at/ })).toBeVisible({ timeout: 30_000 });

  const cut = page.getByRole("region", { name: "Timeline" });
  await cut.getByRole("button", { name: /^Clip 1,/ }).click();
  const tools = page.getByRole("form", { name: "Change the clip" });
  await tools.getByLabel("New length, in seconds").fill("2");
  await tools.getByRole("button", { name: "Apply" }).click();
  await expect(cut.getByRole("button", { name: "Clip 1, from 0.0 s to 2.0 s" })).toBeVisible();
  await expect(page.getByText("Version 2").first()).toBeVisible();

  const id = new URL(page.url()).pathname.split("/").pop()!;
  const srt =
    "1\n00:00:00,000 --> 00:00:01,500\nTwo rooms near Baner hill\n\n2\n00:00:01,500 --> 00:00:03,000\nOpen house on Sunday\n";
  const add = page.getByRole("form", { name: "Add captions" });
  await add.getByLabel("Captions as SRT or VTT").fill(srt);
  await add.getByRole("button", { name: "Add the captions" }).click();
  const caps = page.getByRole("region", { name: "Captions" });
  await expect(caps.getByText("Open house on Sunday")).toBeVisible();
  await caps.getByRole("button", { name: "As an VTT file" }).click();
  await expect(caps.getByRole("textbox", { name: "The captions file" })).toHaveValue(/WEBVTT/);

  await cut.getByRole("button", { name: /^Clip 2,/ }).click();
  await page
    .getByRole("form", { name: "Change the clip" })
    .getByRole("button", { name: "Take the clip out" })
    .click();
  await expect(cut.getByRole("button", { name: /^Clip 2,/ })).toBeHidden();
  const p = (await app.call("content.project_get", { id }, ws)) as {
    body: { tracks: { kind: string; clips: unknown[] }[]; captions: { cues: unknown[] } };
  };
  expect(p.body.tracks.find((t) => t.kind === "video")?.clips).toHaveLength(1);
  expect(p.body.captions.cues).toHaveLength(2);
});

test("a walkthrough is made from rooms and becomes a page once approved", async ({ page, app }) => {
  test.setTimeout(90_000);
  const ws = await app.workspace("Mehta Homes walk");
  await picture(app.call, ws, "living.png", 30);
  await picture(app.call, ws, "balcony.png", 140);
  await picture(app.call, ws, "living-360.png", 200);
  await app.open(page, "/content?view=projects", ws);
  await make(page, "Walkthrough");
  const d = page.getByRole("dialog", { name: "New walkthrough" });
  await d.getByLabel("Property").fill("2 BHK, Baner");
  await d.getByLabel("Area").fill("Baner");
  await d.getByLabel("Room 1").fill("Living room");
  await d.getByRole("checkbox", { name: "living.png" }).first().click();
  await d.getByRole("button", { name: "Add a room" }).click();
  await d.getByLabel("Room 2").fill("Balcony");
  await d.getByRole("checkbox", { name: "balcony.png" }).last().click();
  await d.getByRole("button", { name: "Make the walkthrough" }).click();
  await expect(page).toHaveURL(/\/content\/projects\/prj_/);
  const rooms = page.getByRole("region", { name: "Rooms" });
  await expect(rooms.getByRole("heading", { name: "Balcony" })).toBeVisible();

  // A 360-degree photo for the living room, and a spot on it that leads to the balcony, placed
  // and moved from the keyboard and seen as the visitor will.
  const look = page.getByRole("region", { name: "Looking around" });
  await look.getByRole("button", { name: "Add a 360-degree photo" }).first().click();
  const choose = page.getByRole("dialog", { name: "360-degree photo of Living room" });
  await choose.getByRole("checkbox", { name: "living-360.png" }).click();
  await choose.getByRole("button", { name: "Use it" }).click();
  await look.getByRole("button", { name: "Add a spot" }).click();
  const spot = look.getByRole("button", { name: /^Spot to Balcony/ });
  await expect(spot).toHaveAccessibleName("Spot to Balcony, 0 degrees across, 0 up");
  await spot.focus();
  await page.keyboard.press("Shift+ArrowRight");
  await page.keyboard.press("Shift+ArrowRight");
  await page.keyboard.press("ArrowUp");
  await expect(spot).toHaveAccessibleName("Spot to Balcony, 20 degrees across, 1 up");
  await expect(look.getByText("As the visitor sees it")).toBeVisible();
  await expect(look).toContainText("Go to Balcony");
  await look.getByRole("button", { name: "Save" }).click();
  await expect(look.getByRole("button", { name: "Save" })).toHaveAttribute("aria-disabled", "true");
  const id = page.url().split("/").pop()!;
  const saved = (await app.call("content.project_get", { id }, ws)) as {
    body: { rooms: { panorama?: string; hotspots?: { to: string; yaw: number; pitch: number }[] }[] };
  };
  expect(saved.body.rooms[0]?.panorama).toMatch(/^ast_/);
  expect(saved.body.rooms[0]?.hotspots).toEqual([{ to: "r2", yaw: 20, pitch: 1, label: null }]);

  const web = page.getByRole("region", { name: "Page for the web" });
  await expect(web.getByRole("button", { name: "Make the page" })).toHaveAttribute("aria-disabled", "true");
  await page.getByRole("region", { name: "Review" }).getByRole("button", { name: "Approve" }).click();
  await web.getByRole("button", { name: "Make the page" }).click();
  await expect(web.getByRole("status")).toContainText("It is in the library as");
});
