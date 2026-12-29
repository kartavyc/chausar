import type { Agent, Approval, Conversation, File } from "../../src/contracts";
import { expect, test } from "./fixtures";
import { png } from "./pictures";

const limit = 512 * 1024;
function padded(length: number) {
  const bytes = Buffer.alloc(length);
  Buffer.from(png(120, 64), "base64").copy(bytes);
  return bytes;
}

for (const language of ["en", "hi"] as const) {
  test(`review the selected workspace picture and profile together in ${language}`, async ({ app, page }) => {
    const hindi = language === "hi";
    const ws = await app.workspace("Sample stationery counter");
    const { id } = (await app.call("agents.create", { name: "Leena", role: "Intake" }, ws)) as Agent;
    const file = (await app.call(
      "files.write",
      {
        path: "Marigold.png",
        base64: padded(limit).toString("base64"),
      },
      ws,
    )) as File;
    const read = () => app.call("agents.get", { id }, ws) as Promise<Agent>;
    const prompt = hindi ? "मेरा माल गिनने के बाद ही पैक करें।" : "Count stock before packing.";
    const changes = { instructions: prompt, portrait: { file_id: file.id, version: file.version } };
    app.ai.asked = [];
    app.ai.turns.push({
      when: prompt,
      steps: [
        () => ({ tool: { name: "agents.list", input: {} } }),
        () => ({ tool: { name: "agents.propose_profile", input: { id, changes } } }),
        () => ({ text: "Ready for review." }),
      ],
    });
    await page.addInitScript(
      (language) => localStorage.setItem("chausar.prefs", JSON.stringify({ language })),
      language,
    );
    if (hindi) await page.setViewportSize({ width: 390, height: 844 });
    await app.open(page, "/agents/" + id, ws);
    await page
      .getByRole("button", { name: hindi ? "प्रोफ़ाइल में बदलाव माँगें" : "Ask for profile changes" })
      .click();
    const dialog = page.getByRole("dialog", {
      name: hindi ? "Leena की प्रोफ़ाइल के बदलाव" : "Profile changes for Leena",
    });
    const choose = hindi ? "वर्कस्पेस से तस्वीर चुनें" : "Choose a workspace picture";
    await dialog.getByRole("button", { name: choose }).click();
    const picker = page.getByRole("dialog", { name: choose });
    await picker.getByRole("button", { name: /Marigold.png/ }).click();
    await picker.getByRole("button", { name: hindi ? "यह संस्करण जोड़ें" : "Attach this version" }).click();
    await dialog
      .getByRole("textbox", { name: hindi ? "आप क्या बदलना चाहते हैं?" : "What would you like to change?" })
      .fill(prompt);
    await dialog.getByRole("button", { name: hindi ? "चैट का मसौदा खोलें" : "Open chat draft" }).click();
    const composer = dialog.locator("textarea[data-message]");
    await expect(composer).toHaveValue(new RegExp(prompt));
    expect(app.ai.asked.some((request) => JSON.stringify(request.input).includes(prompt))).toBe(false);
    if (hindi) {
      // On the narrow layout Enter is a line break. The Send button submits the draft.
      const draft = await composer.inputValue();
      await composer.press("Enter");
      expect((await composer.inputValue()).split("\n")).toHaveLength(draft.split("\n").length + 1);
      await dialog.getByRole("button", { name: "भेजें", exact: true }).click();
    } else {
      await composer.press("Enter");
    }
    const card = dialog.getByRole("article", {
      name: hindi ? "एजेंट की प्रोफ़ाइल के बदलाव देखें" : "Review agent profile changes",
    });
    const crop = card.getByRole("img", {
      name: hindi ? "प्रोफ़ाइल के लिए सुझाई गई तस्वीर" : "Proposed profile picture",
    });
    await expect(crop).toBeVisible();
    await expect(card).toContainText(file.name);
    await expect(card).toContainText(hindi ? "तस्वीर का संस्करण" : "Picture version");
    await expect(card).toContainText(
      hindi
        ? "सभी को तस्वीर का यह चौकोर हिस्सा दिखेगा"
        : "Everyone in this workspace will see this square crop.",
    );
    await expect(card).toContainText(prompt);
    const expected = await crop.getAttribute("src");
    expect(expected).toMatch(/^data:image\/png/);
    expect((await read()).portrait).toBeFalsy();
    expect((await read()).instructions).not.toEqual(prompt);
    const [pending] = (await app.call("approvals.list", { state: "pending" }, ws)) as Approval[];
    expect(pending?.input).toEqual({ id, changes });
    expect(JSON.stringify(pending)).not.toContain("base64");
    const save = card.getByRole("button", { name: hindi ? "बदलाव सहेजें" : "Save changes", exact: true });
    await expect(save).toBeEnabled();
    await save.click();
    await expect(card).toContainText(hindi ? "प्रोफ़ाइल के बदलाव सहेजे गए" : "Profile changes saved");
    expect(await read()).toMatchObject({
      instructions: prompt,
      portrait: expect.stringMatching(/^[a-f0-9]{32}$/),
    });
    await page.keyboard.press("Escape");
    await page.reload();
    await expect(page.locator('main img[src^="data:image/png"]').first()).toHaveAttribute("src", expected!);
    expect(await app.call("content.generations", {}, ws)).toEqual([]);
  });
}

test("changing the selected file after review blocks every proposed change", async ({ app, page }) => {
  const ws = await app.workspace("Sample packaging shop");
  const { id } = (await app.call(
    "agents.create",
    { name: "Nila", instructions: "Record the count." },
    ws,
  )) as Agent;
  const chat = (await app.call("conversations.create", { title: "Packing" }, ws)) as Conversation;
  const path = "Leaf.png";
  const file = (await app.call("files.write", { path, base64: png(160, 90) }, ws)) as File;
  const prompt = "Give Nila this picture, rename her Neela and count every box twice.";
  const changes = {
    name: "Neela",
    instructions: "Count every box twice.",
    portrait: { file_id: file.id, version: file.version },
  };
  app.ai.turns.push({
    when: prompt,
    steps: [
      () => ({ tool: { name: "agents.propose_profile", input: { id, changes } } }),
      () => ({ text: "Check the profile." }),
    ],
  });
  await app.open(page, "/chat/" + chat.id, ws);
  const composer = page.locator("textarea[data-message]").last();
  await composer.fill(prompt);
  await page.getByRole("button", { name: "Tools", exact: true }).click();
  await page.getByRole("menuitem", { name: "Browse workspace", exact: true }).click();
  const picker = page.getByRole("dialog", { name: "Browse workspace" });
  await picker.getByRole("button", { name: /Leaf.png/ }).click();
  await picker.getByRole("button", { name: "Attach this version" }).click();
  await composer.press("Enter");
  const card = page.getByRole("article", { name: "Review agent profile changes" });
  const save = card.getByRole("button", { name: "Save changes", exact: true });
  await expect(save).toBeEnabled();
  await app.call("files.write", { path, base64: png(160, 90, 27), expect_version: file.version }, ws);
  await expect(card).toContainText("This picture could not be checked.");
  await expect(card.getByRole("img", { name: "Proposed profile picture" })).toHaveCount(0);
  await expect(save).toBeDisabled();
  await card.getByRole("button", { name: "Reject", exact: true }).click();
  await expect(card).toContainText("Profile changes rejected");
  const current = (await app.call("agents.get", { id }, ws)) as Agent;
  expect(current).toMatchObject({ name: "Nila", instructions: "Record the count." });
  expect(current.portrait).toBeFalsy();
});

test("the local profile form accepts 512 KiB and refuses one byte more before cropping", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Sample printing shop");
  const { id } = (await app.call("agents.create", { name: "Ira" }, ws)) as Agent;
  await app.open(page, "/agents/" + id + "?tab=details", ws);
  const input = page.locator('input[type=file][accept*="image/webp"]').first();
  const image = (length: number) => ({ name: "Flower.png", mimeType: "image/png", buffer: padded(length) });
  await input.setInputFiles(image(limit + 1));
  await expect(page.getByRole("alert").filter({ hasText: "512 KB" })).toBeVisible();
  const crop = page.getByRole("dialog", { name: "Crop picture" });
  await expect(crop).toHaveCount(0);
  await input.setInputFiles(image(limit));
  await expect(crop).toBeVisible();
  await crop.getByRole("button", { name: "Save picture" }).click();
  await expect(page.getByRole("button", { name: "Replace picture" })).toBeVisible();
});
