import { expect, test } from "./fixtures";

for (const hindi of [false, true]) {
  test(`choose legacy HTTP + SSE ${hindi ? "in Hindi" : "in English"}`, async ({ app, page }) => {
    const ws = await app.workspace("Legacy test desk");
    if (hindi) {
      await page.addInitScript(() =>
        localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi" })),
      );
    }
    // Save the real configuration and replace the follow-up connection check in this desktop test.
    await page.routeWebSocket(/.*/, (socket) => {
      const host = socket.connectToServer();
      socket.onMessage((raw) => {
        const message = JSON.parse(String(raw));
        if (message.op === "mcp.test") {
          socket.send(JSON.stringify({ id: message.id, ok: {} }));
        } else {
          host.send(raw);
        }
      });
      host.onMessage((raw) => socket.send(raw));
    });
    await app.open(page, "/connections?tools=mcp", ws);
    const add = hindi ? "टूल सर्वर जोड़ें" : "Add a tool server";
    const legacy = hindi ? "पुराना HTTP + SSE" : "Legacy HTTP + SSE";
    await page.getByRole("button", { name: add, exact: true }).click();
    const dialog = page.getByRole("dialog", { name: add });
    const mode = dialog.getByRole("combobox", { name: hindi ? "कनेक्शन का प्रकार" : "Connection type" });
    await expect(mode).toHaveText(hindi ? "स्ट्रीम करने वाला HTTP" : "Streamable HTTP");
    await mode.click();
    await page.getByRole("option", { name: legacy, exact: true }).click();
    await dialog.getByRole("textbox", { name: hindi ? "नाम" : "Name", exact: true }).fill("Desk notes");
    const url = "http://127.0.0.1:1/events";
    await dialog.locator('input[inputmode="url"]').fill(url);
    await dialog.getByRole("button", { name: hindi ? "जोड़ें" : "Add", exact: true }).click();
    await expect(dialog).toBeHidden();
    const details = page.getByRole("complementary").getByText(legacy, { exact: true });
    await expect(details).toBeVisible();
    await page.reload();
    await page.getByRole("button", { name: "Desk notes", exact: true }).click();
    await expect(details).toBeVisible();
    expect(await app.call("mcp.list", {}, ws)).toMatchObject([
      { title: "Desk notes", transport: { kind: "http", url, legacy_sse: true } },
    ]);
  });
}
