import { expect, test } from "./fixtures";

for (const hindi of [false, true]) {
  test(`server plans and summaries support overrides and rejoining in ${hindi ? "Hindi" : "English"}`, async ({
    app,
    page,
  }) => {
    const ws = await app.workspace("Fictional stationery shop");
    const other = await app.workspace("Fictional workshop");
    const { id } = (await app.call("agents.create", { name: "Asha" }, ws)) as { id: string };
    const plan = () => app.call("agents.opening_plans", { agent_id: id }, ws);
    const timing = (workspace = ws) => app.call("conversations.context_policy", {}, workspace);
    const choose = async (name: string, option: string) => {
      await page.getByRole("combobox", { name, exact: true }).click();
      await page.getByRole("option", { name: option, exact: true }).click();
    };
    if (hindi) {
      await page.addInitScript(() =>
        localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi" })),
      );
    }
    app.ai.asked = [];
    await app.open(page, "/settings/servers", ws);
    const enabled = page.getByRole("switch", {
      name: hindi ? /लंबे काम की शुरुआत/ : /Start longer work with a short plan/,
    });
    await expect(enabled).not.toBeChecked();
    await enabled.click();
    await expect.poll(plan).toMatchObject({ default_on: true, override_on: null });
    await choose(
      hindi ? "पहली योजना पढ़ने का समय" : "Reading time after the first outline",
      hindi ? "5 सेकंड" : "5 seconds",
    );
    await expect.poll(plan).toMatchObject({ pause: "five_seconds" });
    await choose(
      hindi ? "इस सर्वर पर सार कब बनाएँ" : "Summary timing for this server",
      hindi ? "पहले" : "Earlier",
    );
    await expect.poll(() => timing(other)).toMatchObject({ scope: "inherited", timing: "earlier" });
    await page.reload();
    await expect(enabled).toBeChecked();
    await app.open(page, `/agents/${id}?tab=preferences`, ws);
    const individual = hindi ? "इस एजेंट के लिए शुरुआती योजना" : "Opening plans for this agent";
    await choose(individual, hindi ? "बंद" : "Off");
    await expect.poll(plan).toMatchObject({ override_on: false });
    await page.reload();
    await choose(individual, hindi ? "सर्वर की डिफ़ॉल्ट सेटिंग · चालू" : "Server default · On");
    await expect.poll(plan).toMatchObject({ override_on: null, default_on: true });
    await app.open(page, "/settings/ai", ws);
    await page
      .locator("summary")
      .filter({ hasText: hindi ? "अपने आप सार बनाएँ" : "Automatic summaries" })
      .click();
    const local = hindi ? "इस कार्यस्थान में सार कब बनाएँ" : "Summary timing for this workspace";
    await choose(local, hindi ? "बाद में" : "Later");
    await expect.poll(() => timing()).toMatchObject({ scope: "workspace", timing: "later" });
    expect(await timing(other)).toMatchObject({ scope: "inherited", timing: "earlier" });
    await choose(local, hindi ? "सर्वर की डिफ़ॉल्ट सेटिंग · पहले" : "Server default · Earlier");
    await expect.poll(() => timing()).toMatchObject({ scope: "inherited", timing: "earlier" });
    expect(app.ai.asked).toEqual([]);
  });
}
