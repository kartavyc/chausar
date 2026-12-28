import type { Agent, Approval } from "../../src/contracts";
import { expect, test } from "./fixtures";

for (const language of ["en", "hi"] as const) {
  test(`opens an unsent profile request and reviews the exact change by keyboard in ${language}`, async ({
    app,
    page,
  }) => {
    const hindi = language === "hi";
    const workspace = await app.workspace("Sample bindery");
    const agent = (await app.call(
      "agents.create",
      { name: "Leena", role: "Intake assistant", instructions: "Record the binding request." },
      workspace,
    )) as Agent;
    const profile = () => app.call("agents.get", { id: agent.id }, workspace);
    const prompt = hindi ? "लीना का पद स्टॉक समन्वयक करें।" : "Make Leena the stock coordinator.";
    const changes = { role: hindi ? "स्टॉक समन्वयक" : "Stock coordinator" };
    app.ai.asked = [];
    app.ai.turns.push({
      when: prompt,
      steps: [
        () => ({ tool: { name: "agents.list", input: {} } }),
        () => ({ tool: { name: "agents.propose_profile", input: { id: agent.id, changes } } }),
        () => ({ text: hindi ? "समीक्षा के लिए प्रस्ताव तैयार है।" : "The proposal is ready to review." }),
      ],
    });
    await page.addInitScript(
      (value) => localStorage.setItem("chausar.prefs", JSON.stringify({ language: value })),
      language,
    );
    await app.open(page, `/agents/${agent.id}`, workspace);
    const ask = page.getByRole("button", {
      name: hindi ? "प्रोफ़ाइल में बदलाव माँगें" : "Ask for profile changes",
    });

    const instructions = page.getByRole("textbox", { name: "How it should work" });
    if (!hindi) {
      await instructions.fill("Keep this unsaved edit for later.");
      await app.call(
        "agents.update",
        { id: agent.id, instructions: "Check the catalogue first." },
        workspace,
      );
      await instructions.blur();
      await expect(page.getByText("This field changed elsewhere. Your edit is still above.")).toBeVisible();
    }

    await ask.focus();
    await ask.press("Enter");
    const dialog = page.getByRole("dialog", {
      name: hindi ? "Leena की प्रोफ़ाइल के बदलाव" : "Profile changes for Leena",
    });
    const request = dialog.getByRole("textbox", {
      name: hindi ? "आप क्या बदलना चाहते हैं?" : "What would you like to change?",
    });
    await expect(request).toBeFocused();
    await request.fill(prompt);
    await request.press("Tab");
    const open = dialog.getByRole("button", { name: hindi ? "चैट का मसौदा खोलें" : "Open chat draft" });
    await expect(open).toBeFocused();
    await open.press("Enter");

    const composer = dialog.locator("textarea[data-message]");
    const draftIntro = hindi
      ? `आईडी ${agent.id} वाले एजेंट की प्रोफ़ाइल में ये बदलाव सुझाएँ। कुछ स्पष्ट न हो तो मुझसे पूछें।`
      : `Propose these profile changes for the agent with ID ${agent.id}. Ask me if anything is unclear.`;
    await expect(composer).toHaveValue(draftIntro + "\n\n" + prompt);
    expect(app.ai.asked?.some((body) => JSON.stringify(body).includes(prompt))).toBe(false);
    expect(await profile()).toMatchObject({ role: agent.role });

    await composer.press("Enter");
    const card = dialog.getByRole("article", {
      name: hindi ? "एजेंट की प्रोफ़ाइल के बदलाव देखें" : "Review agent profile changes",
    });
    const save = card.getByRole("button", { name: hindi ? "बदलाव सहेजें" : "Save changes", exact: true });
    await expect(card.getByText("Intake assistant", { exact: true })).toBeVisible();
    await expect(card.getByText(changes.role, { exact: true })).toBeVisible();
    const approvals = (await app.call("approvals.list", {}, workspace)) as Approval[];
    const review = approvals.find((a) => a.tool === "agents.propose_profile" && a.state === "pending");
    expect(review?.input).toEqual({ id: agent.id, changes });
    expect(review?.facts.shown?.map((row) => row.label)).toEqual(["Agent", "Role"]);
    expect(await profile()).toMatchObject({ role: agent.role });

    await save.focus();
    await save.press("Enter");
    await expect(
      card.getByText(hindi ? "प्रोफ़ाइल के बदलाव सहेजे गए" : "Profile changes saved", { exact: true }),
    ).toBeVisible();
    expect(await profile()).toMatchObject(changes);

    await page.keyboard.press("Escape");
    await expect(dialog).toBeHidden();
    await expect(
      page.getByRole("button", { name: hindi ? "प्रोफ़ाइल की चैट खोलें" : "Open profile chat" }),
    ).toBeFocused();
    if (!hindi) await expect(instructions).toHaveValue("Keep this unsaved edit for later.");
  });
}
