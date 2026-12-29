import { DatabaseSync } from "node:sqlite";
import { expect, test } from "./fixtures";
import type { Conversation, Message } from "../../src/contracts";

const fence = (lang: string, body: unknown) =>
  "\x60\x60\x60" + lang + "\n" + JSON.stringify(body) + "\n\x60\x60\x60";

const workshopForm = {
  title: "Workshop brief",
  description: "Adjust the details below, then add your answers to your draft.",
  fields: [
    { id: "topic", label: "Topic", kind: "text", required: true, value: "Portfolio review" },
    {
      id: "format",
      label: "Format",
      kind: "segmented",
      required: true,
      options: ["Online", "In person", "Hybrid"],
      value: "Online",
    },
    {
      id: "seats",
      label: "Seats",
      kind: "number",
      required: true,
      min: 1,
      max: 50,
      unit: "people",
      value: 12,
    },
    { id: "email", label: "Contact email", kind: "email", value: "asha@sample.example" },
    {
      id: "extras",
      label: "Materials",
      kind: "multi_select",
      options: ["Slides", "Workbook", "Recording"],
      value: ["Slides"],
    },
    { id: "notes", label: "Notes", kind: "long_text", placeholder: "Add any special needs" },
    { id: "remind", label: "Send reminder", kind: "checkbox", value: true },
  ],
};

const vendorTable = {
  title: "Print vendors",
  description: "Filter by city, compare options or quote your selected rows.",
  selection: "multiple",
  filterBy: "city",
  columns: [
    { key: "vendor", label: "Vendor" },
    { key: "city", label: "City" },
    { key: "price", label: "Price", numeric: true },
    { key: "days", label: "Days", numeric: true },
  ],
  rows: [
    { vendor: "Pine Press", city: "Bengaluru", price: { minor: 245000, currency: "INR" }, days: 2 },
    { vendor: "Fern Print", city: "Pune", price: { minor: 185000, currency: "INR" }, days: 4 },
    { vendor: "Cedar Works", city: "Bengaluru", price: { minor: 220000, currency: "INR" }, days: 2 },
    { vendor: "Willow @everyone", city: "Pune", price: { minor: 195000, currency: "INR" }, days: 3 },
  ],
};

test("interactive multi-field form validates, preserves edits across views and quotes deliberately without sending", async ({
  app,
  page,
}, info) => {
  const ws = await app.workspace("Sunday Studio");
  const chat = (await app.call("conversations.create", { title: "Workshop setup" }, ws)) as Conversation;
  const prompt = "Help me collect details for Sunday's workshop";
  app.ai.turns.push({
    when: prompt,
    steps: [() => ({ text: "Here is a quick brief to review.\n\n" + fence("form", workshopForm) })],
  });

  await app.open(page, "/chat/" + chat.id, ws);
  await page.setViewportSize({ width: 1320, height: 860 });
  const composer = page.getByRole("textbox", { name: /Message/ }).last();
  await composer.fill(prompt);
  await composer.press("Enter");

  const topic = page.getByLabel("Topic", { exact: true });
  const seats = page.getByLabel("Seats (people)", { exact: true });
  const email = page.getByLabel(/Contact email/);
  await expect(topic).toHaveValue("Portfolio review");
  await expect(seats).toHaveValue("12");

  // Trigger validation errors on required field, number range and email format.
  await topic.fill("   ");
  await seats.fill("99");
  await email.fill("not-an-email");
  const quoteButton = page.getByRole("button", { name: "Quote answers in draft" });
  await quoteButton.click();

  await expect(page.getByText("Topic is needed.")).toBeVisible();
  await expect(page.getByText("Enter a number between 1 and 50.")).toBeVisible();
  await expect(page.getByText("Enter a valid email address for Contact email.")).toBeVisible();
  await expect(page.getByText("Check 3 fields above before adding to your draft.")).toBeVisible();
  await expect(topic).toBeFocused();
  await expect(composer).toHaveValue("");

  // Fix values, toggle options with keyboard and inspect live preview.
  await topic.fill("Design systems workshop");
  await seats.fill("20");
  await email.fill("meera@sample.example");
  await page.getByRole("radio", { name: "Online" }).focus();
  await page.keyboard.press("ArrowRight");
  await expect(page.getByRole("radio", { name: "In person" })).toBeChecked();
  await page.getByRole("checkbox", { name: "Recording" }).focus();
  await page.keyboard.press("Space");
  await expect(page.getByText("5 changes")).toBeVisible();

  await page.getByText("Preview reply").click();
  await expect(page.locator("pre").filter({ hasText: "Design systems workshop" })).toContainText(
    "Seats: 20 people",
  );

  // Move to side panel and expand without losing edits.
  await page.getByRole("button", { name: "Keep beside chat" }).click();
  const drawer = page.getByRole("region", { name: "Reply beside chat" });
  await expect(drawer.getByLabel("Topic", { exact: true })).toHaveValue("Design systems workshop");
  // Secret values entered by the user disable quoting/replying and never leak into preview or draft.
  await drawer.getByLabel(/Notes/).fill("sk-proj-1234567890abcdef");
  await expect(drawer.getByText("Remove private keys, tokens or passwords from Notes.")).toBeVisible();
  await expect(drawer.getByRole("button", { name: "Quote answers in draft" })).toBeDisabled();
  await expect(drawer.getByRole("button", { name: "Reply to this in draft" })).toBeDisabled();
  await drawer.getByLabel(/Notes/).fill("Need projector");
  await expect(drawer.getByRole("button", { name: "Reply to this in draft" })).toBeEnabled();
  await page.screenshot({ path: info.outputPath("form-beside.png") });

  await drawer.getByRole("button", { name: "Expand interactive reply" }).click();
  const dialog = page.getByRole("dialog", { name: "Workshop brief" });
  await expect(dialog.getByLabel(/Notes/)).toHaveValue("Need projector");

  // Quote into draft via keyboard shortcut inside form.
  await dialog.getByLabel("Topic", { exact: true }).press("Control+Enter");
  await expect(dialog).toHaveCount(0);
  await expect(composer).toHaveValue(
    [
      "> Workshop brief",
      "> Topic: Design systems workshop",
      "> Format: In person",
      "> Seats: 20 people",
      "> Contact email: meera@sample.example",
      "> Materials: Slides, Recording",
      "> Notes: Need projector",
      "> Send reminder: Yes",
    ].join("\n") + "\n\n",
  );
  await expect(drawer.getByText("Added to your draft. Review and send when ready.")).toBeVisible();

  // Answering the original turn binds reply_to in the composer without automatically sending.
  await composer.fill("");
  await drawer.getByRole("button", { name: "Reply to this in draft" }).click();
  await expect(page.getByText("Replying to")).toBeVisible();
  await expect(composer).toHaveValue(
    [
      "> Workshop brief",
      "> Topic: Design systems workshop",
      "> Format: In person",
      "> Seats: 20 people",
      "> Contact email: meera@sample.example",
      "> Materials: Slides, Recording",
      "> Notes: Need projector",
      "> Send reminder: Yes",
    ].join("\n") + "\n\n",
  );
  await expect(drawer.getByText("Reply prepared in your draft. Review and send when ready.")).toBeVisible();
  await page.getByRole("button", { name: "Do not reply to this" }).click();

  // Editing after quoting marks the block as edited since last quote, and never auto-sends.
  await drawer.getByLabel("Topic", { exact: true }).fill("Updated workshop");
  await expect(drawer.getByText("Edited since adding to draft.")).toBeVisible();
  await expect(page.getByRole("article", { name: "You said" })).toHaveCount(1);
  expect(await app.call("tasks.list", {}, ws)).toEqual([]);

  // Reset restores the agent's original values.
  await drawer.getByRole("button", { name: "Reset answers" }).click();
  await expect(drawer.getByLabel("Topic", { exact: true })).toHaveValue("Portfolio review");
});

test("filterable selectable data block supports category filter, sorting, comparison, note and single-select mode", async ({
  app,
  page,
}, info) => {
  const ws = await app.workspace("Harbour Press");
  const chat = (await app.call("conversations.create", { title: "Vendor shortlist" }, ws)) as Conversation;
  const singleTable = {
    title: "Delivery slots",
    selection: "single",
    columns: [
      { key: "slot", label: "Slot" },
      { key: "fee", label: "Fee", numeric: true },
    ],
    rows: [
      { slot: "Tuesday morning", fee: 0 },
      { slot: "Wednesday evening", fee: 150 },
    ],
  };
  const prompt = "Compare our print vendors and delivery slots";
  app.ai.turns.push({
    when: prompt,
    steps: [
      () => ({
        text:
          "Filter the vendors below and pick a delivery slot.\n\n" +
          fence("table", vendorTable) +
          "\n\n" +
          fence("table", singleTable),
      }),
    ],
  });

  await app.open(page, "/chat/" + chat.id, ws);
  await page.setViewportSize({ width: 1320, height: 880 });
  const composer = page.getByRole("textbox", { name: /Message/ }).last();
  await composer.fill(prompt);
  await composer.press("Enter");

  const vendors = page.getByRole("table", { name: "Print vendors" });
  await expect(vendors).toContainText("Pine Press");
  await expect(vendors).toContainText("Fern Print");

  // Filter by category (City -> Pune), verify Bengaluru rows disappear and mention is neutralized in quote.
  await page.getByRole("combobox", { name: "Filter by City" }).click();
  await page.getByRole("option", { name: "Pune", exact: true }).click();
  await expect(vendors).not.toContainText("Pine Press");
  await expect(vendors).toContainText("Fern Print");
  await expect(vendors).toContainText("Willow @everyone");

  // Select both visible Pune rows and open side-by-side comparison before returning to quote one with a note.
  await vendors.getByRole("row").filter({ hasText: "Fern Print" }).getByRole("checkbox").click();
  await vendors.getByRole("row").filter({ hasText: "Willow" }).getByRole("checkbox").click();
  await page.getByRole("button", { name: "Compare selected" }).click();
  const comparison = page.getByRole("region", { name: "Comparison", exact: true });
  await expect(comparison).toContainText("Fern Print");
  await expect(comparison).toContainText("Willow @everyone");
  await page.getByRole("button", { name: "Back to data" }).click();
  await vendors.getByRole("row").filter({ hasText: "Fern Print" }).getByRole("checkbox").click();

  await page.getByRole("textbox", { name: "Note for your reply" }).fill("Check sample stock first");
  await page.screenshot({ path: info.outputPath("table-selected.png") });
  await page.getByRole("button", { name: "Quote rows in draft" }).first().click();

  await expect(composer).toHaveValue(
    "> Print vendors\n> Vendor | City | Price | Days\n> Willow ＠everyone | Pune | ₹1,950 | 3\n> Note: Check sample stock first\n\n",
  );
  await expect(composer).not.toHaveValue(/Pine Press|Cedar Works|Fern Print/);

  // Single-select table allows only one row at a time and appends cleanly to the existing draft.
  const slots = page.getByRole("table", { name: "Delivery slots" });
  await slots.getByRole("row").filter({ hasText: "Tuesday morning" }).getByRole("checkbox").click();
  await slots.getByRole("row").filter({ hasText: "Wednesday evening" }).getByRole("checkbox").click();
  await expect(
    slots.getByRole("row").filter({ hasText: "Tuesday morning" }).getByRole("checkbox"),
  ).not.toBeChecked();
  await expect(
    slots.getByRole("row").filter({ hasText: "Wednesday evening" }).getByRole("checkbox"),
  ).toBeChecked();
  await page.getByRole("button", { name: "Quote rows in draft" }).last().click();
  await expect(composer).toHaveValue(/Willow ＠everyone[\s\S]*Delivery slots[\s\S]*Wednesday evening/);
  await expect(page.getByRole("article", { name: "You said" })).toHaveCount(1);
});

test("multiple blocks keep independent state and stale in-place edits require explicit reload before quoting", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Editorial Desk");
  const chat = (await app.call("conversations.create", { title: "Issue plan" }, ws)) as Conversation;
  const firstForm = {
    title: "Speaker details",
    fields: [{ id: "speaker", label: "Speaker", kind: "text", required: true, value: "Kavita" }],
  };
  const secondForm = {
    title: "Venue notes",
    fields: [{ id: "room", label: "Room", kind: "text", required: true, value: "Courtyard" }],
  };
  const thirdTable = {
    title: "Session slots",
    columns: [{ key: "slot", label: "Slot" }],
    rows: [{ slot: "10:00 AM" }, { slot: "2:00 PM" }],
  };
  const prompt = "Prepare speaker, venue and slot blocks";
  app.ai.turns.push({
    when: prompt,
    steps: [
      () => ({
        text:
          "Review these blocks.\n\n" +
          fence("form", firstForm) +
          "\n\n" +
          fence("form", secondForm) +
          "\n\n" +
          fence("table", thirdTable),
      }),
    ],
  });

  await app.open(page, "/chat/" + chat.id, ws);
  await page.setViewportSize({ width: 1320, height: 860 });
  const composer = page.getByRole("textbox", { name: /Message/ }).last();
  await composer.fill(prompt);
  await composer.press("Enter");

  const speaker = page.getByLabel("Speaker", { exact: true });
  const room = page.getByLabel("Room", { exact: true });
  const slotsTable = page.getByRole("table", { name: "Session slots" });
  await expect(speaker).toHaveValue("Kavita");
  await expect(room).toHaveValue("Courtyard");

  // Edit the first form and select a row in the table; leave the second form untouched.
  await speaker.fill("Kavita Rao");
  await slotsTable.getByRole("row").filter({ hasText: "10:00 AM" }).getByRole("checkbox").click();
  await expect(room).toHaveValue("Courtyard");

  // Simulate an in-place message revision arriving from the engine while the first form and table are dirty.
  const messages = (await app.call("messages.list", { conversation_id: chat.id }, ws)) as Message[];
  const reply = messages.find((m) => m.sender.kind === "agent" && m.state === "complete")!;
  const updatedFirst = {
    title: "Speaker details",
    fields: [{ id: "speaker", label: "Speaker", kind: "text", required: true, value: "Rohan Mehta" }],
  };
  const updatedSecond = {
    title: "Venue notes",
    fields: [{ id: "room", label: "Room", kind: "text", required: true, value: "Garden Hall" }],
  };
  const updatedThird = {
    title: "Session slots",
    columns: [{ key: "slot", label: "Slot" }],
    rows: [{ slot: "11:30 AM" }, { slot: "4:00 PM" }],
  };
  const updatedText =
    "Review these blocks.\n\n" +
    fence("form", updatedFirst) +
    "\n\n" +
    fence("form", updatedSecond) +
    "\n\n" +
    fence("table", updatedThird);
  const db = new DatabaseSync(app.home + "/chausar.sqlite");
  try {
    db.exec("PRAGMA busy_timeout = 4000; BEGIN");
    db.prepare("UPDATE message_parts SET body = ? WHERE message_id = ? AND idx = 0").run(
      JSON.stringify({ type: "text", text: updatedText }),
      reply.id,
    );
    db.prepare("UPDATE messages SET text = ?, updated_at = updated_at + 1000 WHERE id = ?").run(
      updatedText,
      reply.id,
    );
    db.exec("COMMIT");
  } finally {
    db.close();
  }
  // Emit a live message event without reloading the page.
  await app.call("messages.pin", { id: reply.id, pinned: true }, ws);

  // Untouched second block updates automatically; dirty form and dirty table warn and block stale quoting.
  await expect(room).toHaveValue("Garden Hall");
  await expect(page.getByText("This block changed. Review the updated version before quoting.")).toHaveCount(
    2,
  );
  await expect(speaker).toHaveValue("Kavita Rao");
  const firstQuote = page.getByRole("button", { name: "Quote answers in draft" }).first();
  const firstReply = page.getByRole("button", { name: "Reply to this in draft" }).first();
  const firstReset = page.getByRole("button", { name: "Reset answers" }).first();
  const tableQuote = page.getByRole("button", { name: "Quote rows in draft" });
  await expect(firstQuote).toBeDisabled();
  await expect(firstReply).toBeDisabled();
  await expect(firstReset).toBeDisabled();
  await expect(tableQuote).toBeDisabled();
  await speaker.press("Control+Enter");
  await expect(composer).toHaveValue("");

  // Loading the updated blocks clears both stale guards and allows quoting or replying with fresh values.
  const reloadButtons = page.getByRole("button", { name: "Load updated block" });
  await reloadButtons.first().click();
  await expect(speaker).toHaveValue("Rohan Mehta");
  await expect(firstQuote).toBeEnabled();
  await expect(firstReply).toBeEnabled();
  await firstReply.click();
  await expect(page.getByText("Replying to")).toBeVisible();
  await expect(composer).toHaveValue("> Speaker details\n> Speaker: Rohan Mehta\n\n");

  await reloadButtons.first().click();
  await expect(slotsTable).toContainText("11:30 AM");
  await slotsTable.getByRole("row").filter({ hasText: "11:30 AM" }).getByRole("checkbox").click();
  await page.getByRole("button", { name: "Quote rows in draft" }).click();
  await expect(composer).toHaveValue(/Speaker: Rohan Mehta[\s\S]*Session slots[\s\S]*11:30 AM/);
});

test("malformed, secret and script-bearing blocks never execute HTML, request secrets or run tools", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Safety Check");
  const chat = (await app.call("conversations.create", { title: "Guardrails" }, ws)) as Conversation;
  const prompt = "Show safety samples";
  const text = [
    fence("form", {
      title: "Secret prompt",
      fields: [{ id: "apiKey", label: "API Key", kind: "text", required: true }],
    }),
    fence("form", {
      title: "Hidden op",
      submit: { op: "tasks.create", input: {} },
      fields: [{ id: "topic", label: "Topic", kind: "text" }],
    }),
    fence("table", {
      title: "Hidden fields",
      columns: [{ key: "name", label: "Name" }],
      rows: [{ name: "Safe", hidden: "secret-leak" }],
    }),
    fence("form", {
      title: "Literal text",
      fields: [
        {
          id: "label",
          label: "Label",
          kind: "text",
          required: true,
          value:
            '<script>window.__pwned=1</script><img src="https://unused.invalid/x" onerror="window.__pwned=2">',
        },
      ],
    }),
  ].join("\n\n");

  const outside: string[] = [];
  page.on("request", (req) => {
    if (req.url().includes("unused.invalid")) outside.push(req.url());
  });
  app.ai.turns.push({ when: prompt, steps: [() => ({ text })] });

  await app.open(page, "/chat/" + chat.id, ws);
  const composer = page.getByRole("textbox", { name: /Message/ }).last();
  await composer.fill(prompt);
  await composer.press("Enter");

  await expect(page.getByText(/This preview is incomplete/)).toHaveCount(3);
  await expect(page.getByRole("button", { name: "Quote answers in draft" })).toHaveCount(1);
  await expect(page.getByLabel("Label", { exact: true })).toHaveValue(
    '<script>window.__pwned=1</script><img src="https://unused.invalid/x" onerror="window.__pwned=2">',
  );
  expect(await page.evaluate(() => (window as unknown as { __pwned?: number }).__pwned)).toBeUndefined();
  expect(outside).toEqual([]);
  expect(await app.call("tasks.list", {}, ws)).toEqual([]);
});

test("Hindi narrow viewport renders forms and tables without horizontal overflow", async ({
  app,
  page,
}, info) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await page.addInitScript(() =>
    localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi", theme: "light" })),
  );
  const ws = await app.workspace("रविवार कार्यशाला");
  const chat = (await app.call("conversations.create", { title: "योजना" }, ws)) as Conversation;
  const hiForm = {
    title: "कार्यशाला विवरण",
    fields: [
      { id: "subject", label: "विषय", kind: "text", required: true, value: "" },
      {
        id: "mode",
        label: "माध्यम",
        kind: "segmented",
        required: true,
        options: ["ऑनलाइन", "व्यक्तिगत"],
        value: "ऑनलाइन",
      },
    ],
  };
  const hiTable = {
    title: "प्रिंट विकल्प",
    filterBy: "city",
    columns: [
      { key: "name", label: "प्रिंटर" },
      { key: "city", label: "शहर" },
      { key: "days", label: "दिन", numeric: true },
    ],
    rows: [
      { name: "तरंग प्रेस", city: "पुणे", days: 2 },
      { name: "धारा प्रिंट", city: "जयपुर", days: 4 },
    ],
  };
  const prompt = "कार्यशाला के विकल्प दिखाएँ";
  app.ai.turns.push({
    when: prompt,
    steps: [() => ({ text: fence("form", hiForm) + "\n\n" + fence("table", hiTable) })],
  });

  await app.open(page, "/chat/" + chat.id, ws);
  const composer = page.locator("textarea[data-message]");
  await composer.fill(prompt);
  await page.getByRole("button", { name: "भेजें", exact: true }).click();

  await expect(page.getByRole("heading", { name: "कार्यशाला विवरण" })).toBeVisible();
  await expect(page.getByRole("heading", { name: "प्रिंट विकल्प" })).toBeVisible();
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(390);

  // Trigger Hindi validation error, then fix and verify mobile expansion sheet.
  await page.getByRole("button", { name: "जवाब ड्राफ़्ट में जोड़ें" }).click();
  await expect(page.getByText("विषय भरना ज़रूरी है।")).toBeVisible();
  await expect(page.getByText("ड्राफ़्ट में जोड़ने से पहले ऊपर 1 फ़ील्ड जाँचें।")).toBeVisible();
  await page.getByLabel("विषय", { exact: true }).fill("डिज़ाइन समीक्षा");

  await page.getByRole("button", { name: "जवाब बड़ा करके देखें" }).first().click();
  const sheet = page.getByRole("dialog", { name: "कार्यशाला विवरण" });
  await expect(sheet.getByLabel("विषय", { exact: true })).toHaveValue("डिज़ाइन समीक्षा");
  await page.screenshot({ path: info.outputPath("hindi-narrow-form.png") });
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(390);

  await sheet.getByRole("button", { name: "ड्राफ़्ट में इसका जवाब दें" }).click();
  await expect(sheet).toHaveCount(0);
  await expect(page.getByText("इसका जवाब", { exact: true })).toBeVisible();
  await expect(composer).toHaveValue("> कार्यशाला विवरण\n> विषय: डिज़ाइन समीक्षा\n> माध्यम: ऑनलाइन\n\n");
  await expect(page.getByRole("article", { name: "आपने कहा" })).toHaveCount(1);
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(390);
});
