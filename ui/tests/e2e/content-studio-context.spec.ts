import type { Brand, Message } from "../../src/contracts";
import { expect, test } from "./fixtures";
import { picture } from "./pictures";

test("review the exact Studio request and offer the chosen photo separately to a campaign", async ({
  app,
  page,
}, info) => {
  const ws = await app.workspace("North studio");
  const brand = (await app.call("content.brand_save", { kit: { name: "Copper Lane" } }, ws)) as Brand;
  await app.call("content.brand_save", { kit: { name: "Fern House" } }, ws);
  const photo = await picture(app.call, ws, "private-shoot.png");
  await page.setViewportSize({ width: 1280, height: 820 });
  await app.open(page, "/content", ws);
  const studio = page.getByRole("region", { name: "Create content" });
  await studio.getByRole("radio", { name: "Photo", exact: true }).click();
  await studio.getByRole("checkbox", { name: "private-shoot.png" }).check();
  const kit = studio.getByRole("combobox", { name: "Brand kit" });
  await kit.click();
  await page.getByRole("option", { name: "Copper Lane" }).click();
  await studio.getByRole("radio", { name: "Landscape" }).click();
  await studio.getByRole("textbox", { name: "Headline" }).fill("Fill the Saturday class");
  await studio
    .getByRole("textbox", { name: "Line under it" })
    .fill("Two pottery sessions for the price of one");
  await studio.getByText("Review message", { exact: true }).click();
  const preview = studio.locator("details[open] p").filter({ hasText: "Draft three campaign ideas" });
  const description = "Photo · LinkedIn · Landscape · 1200 × 627 px";
  await expect(preview).toContainText("Copper Lane · " + description);
  const text = await preview.innerText();
  expect(text).toContain("Fill the Saturday class");
  expect(text).toContain("Two pottery sessions");
  expect(text).toContain("No image is attached");
  expect(text).not.toContain("Fern House");
  await expect(app.call("conversations.list", {}, ws)).resolves.toEqual([]);
  const ask = studio.getByRole("button", { name: "Brainstorm in chat" });
  await expect(studio.getByRole("img", { name: "Design preview" })).toBeVisible();
  await expect(studio.getByText("Updating preview")).toHaveCount(0);
  await ask.scrollIntoViewIfNeeded();
  await page.screenshot({ path: info.outputPath("studio-review.png") });
  await ask.click();
  await expect(page).toHaveURL(/\/chat\//);
  const conversation_id = new URL(page.url()).pathname.split("/").pop();
  const messages = (await app.call("messages.list", { conversation_id }, ws)) as Message[];
  // messages.list is newest first. The reply may have arrived before navigation finishes.
  const requests = messages.filter((m) => m.sender.kind === "owner" || m.sender.kind === "person");
  expect(requests).toHaveLength(1);
  expect(requests[0]?.parts).toEqual([{ type: "text", text }]);
  expect(JSON.stringify(requests[0]?.parts)).not.toContain(photo);
  expect(text).not.toContain("private-shoot");
  await page.goto(app.url + "/content");
  const plan = page.getByRole("button", { name: "Plan a campaign" });
  await plan.click();
  const dialog = page.getByRole("dialog", { name: "New campaign" });
  const usePhoto = dialog.getByRole("checkbox", { name: "Use this photo in the campaign" });
  await expect(usePhoto).toBeVisible();
  await expect(usePhoto).not.toBeChecked();
  await expect(dialog.getByRole("combobox", { name: "Brand kit" })).toContainText("Copper Lane");
  await expect(dialog.getByRole("checkbox", { name: "LinkedIn" })).toBeChecked();
  await expect(dialog.getByRole("checkbox", { name: "Instagram" })).not.toBeChecked();
  await expect(dialog.getByLabel("Tone")).toHaveValue(description);
  await usePhoto.check();
  await expect(dialog.getByRole("checkbox", { name: "private-shoot.png" })).toBeChecked();
  await dialog.getByRole("button", { name: "Cancel" }).click();
  await page.setViewportSize({ width: 390, height: 844 });
  await plan.click();
  await expect(usePhoto).toBeVisible();
  await expect(usePhoto).not.toBeChecked();
  await usePhoto.check();
  await expect.poll(() => dialog.evaluate((e) => e.scrollWidth <= e.clientWidth + 1)).toBe(true);
  await page.screenshot({ path: info.outputPath("studio-campaign-phone.png") });
  await dialog.getByLabel("Name", { exact: true }).fill("Open Saturday");
  await dialog.getByLabel("Who it is for").fill("Local artists");
  await dialog.getByRole("button", { name: "Start the campaign" }).click();
  await expect(page).toHaveURL(/\/content\/projects\/prj_/);
  const id = new URL(page.url()).pathname.split("/").pop();
  await expect(app.call("content.project_get", { id }, ws)).resolves.toMatchObject({
    brand_id: brand.id,
    body: {
      brief: {
        goal: "Fill the Saturday class",
        offer: "Two pottery sessions for the price of one",
        tone: description,
        channels: ["linkedin"],
        asset_ids: [photo],
      },
    },
  });
});

test("hidden pictures, quote credits and workspace drafts stay in their own context", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Studio A");
  await app.workspace("Studio briefs archive");
  const destination = await app.workspace("Studio B");
  await picture(app.call, ws, "atelier.png");
  await app.open(page, "/content", ws);
  await page.getByRole("radio", { name: "Photo", exact: true }).click();
  await page.getByRole("checkbox", { name: "atelier.png" }).check();
  await page.getByRole("radio", { name: "Quote", exact: true }).click();
  await page.getByRole("textbox", { name: "Quote", exact: true }).fill("Wonderful open studio");
  await page.getByRole("textbox", { name: "Who said it" }).fill("Anita");
  await page.getByText("Review message", { exact: true }).click();
  const request = page.locator("details[open] p").filter({ hasText: "Draft three campaign ideas" });
  await expect(request).toContainText("Wonderful open studio — Anita");
  await expect(request).not.toContainText("I have a photo");
  await page.getByRole("button", { name: "Plan a campaign" }).click();
  const dialog = page.getByRole("dialog", { name: "New campaign" });
  await expect(dialog.getByLabel("Offer")).toHaveValue("");
  await expect(dialog.getByLabel("What it is for")).toHaveValue("Wonderful open studio — Anita");
  await expect(dialog.getByRole("checkbox", { name: "Use this photo in the campaign" })).toHaveCount(0);
  await expect(dialog.getByRole("checkbox", { name: "atelier.png" })).not.toBeChecked();
  await dialog.getByRole("button", { name: "Cancel" }).click();
  await page.goto(app.url + "/chat/new");
  await page.getByRole("button", { name: "Who can read this chat?" }).click();
  await page
    .getByRole("region", { name: "Switch workspace" })
    .getByRole("button", { name: "Studio B", exact: true })
    .click();
  await expect
    .poll(() => page.evaluate(() => sessionStorage.getItem("chausar.window-workspace." + location.host)))
    .toBe(destination);
  await page.getByRole("link", { name: "Content", exact: true }).click();
  await expect(page.getByRole("textbox", { name: "Headline" })).toHaveValue("");
  await expect(page.getByRole("button", { name: "Brainstorm in chat" })).toBeDisabled();
  await page.getByRole("button", { name: "Plan a campaign" }).click();
  await expect(dialog.getByLabel("What it is for")).toHaveValue("");
  await expect(dialog.getByRole("checkbox", { name: "atelier.png" })).toHaveCount(0);
});

test("a viewer on a shared device cannot use the owner's Studio handoff", async ({ app, page }) => {
  const ws = await app.workspace("Shared studio");
  await app.open(page, "/content", ws);
  await page.getByRole("textbox", { name: "Headline" }).fill("A private idea");
  const { code } = (await app.call("devices.pair_start", {
    name: "Observer",
    role: "viewer",
    workspaces: [ws],
  })) as { code: string };
  const response = await fetch(app.url + "/api/pair", {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ code, name: "Observer" }),
  });
  const { ok } = (await response.json()) as { ok: { token: string } };
  await page.goto(app.url + "/#token=" + ok.token);
  await page.goto(app.url + "/content");
  await expect(page.getByRole("radio", { name: "Library", exact: true })).toBeChecked();
  await expect(page.getByRole("region", { name: "Create content" })).toHaveCount(0);
  await expect(page.getByRole("button", { name: "Plan a campaign" })).toHaveCount(0);
  await expect(page.getByText("Review message")).toHaveCount(0);
});
