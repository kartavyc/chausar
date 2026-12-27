import { createServer } from "node:http";
import type { AddressInfo } from "node:net";
import { expect, test } from "./fixtures";

test("the owner reviews selected chat text, then clears its memory service copy", async ({ app, page }) => {
  const requests: { method: string | undefined; path: string | undefined; body: string }[] = [];
  const memory = createServer(async (request, response) => {
    let body = "";
    for await (const chunk of request) body += String(chunk);
    requests.push({ method: request.method, path: request.url, body });
    response.writeHead(204).end();
  });
  await new Promise<void>((resolve, reject) => {
    memory.once("error", reject);
    memory.listen(0, "127.0.0.1", resolve);
  });
  const origin = `http://127.0.0.1:${(memory.address() as AddressInfo).port}`;
  try {
    const ws = await app.workspace("Orchard");
    const chat = (await app.call("conversations.create", { title: "Opening hours" }, ws)) as { id: string };
    await app.call("messages.send", { conversation_id: chat.id, text: "We open on Tuesday." }, ws);
    await app.open(page, `/chat/${chat.id}`, ws);
    const openService = async () => {
      await page.getByRole("button", { name: "More for this conversation" }).last().click();
      await page.getByRole("menuitem", { name: "Memory service", exact: true }).click();
    };
    await openService();
    const dialog = page.getByRole("dialog", { name: "Memory service" });
    await dialog.getByLabel("Memory service origin").fill(origin);
    await dialog.getByRole("checkbox", { name: "You We open on Tuesday." }).check();
    await dialog.getByRole("button", { name: "Review selected turns" }).click();
    await expect(dialog.getByText(`${origin}/v1/conversation-memory`)).toBeVisible();
    await expect(dialog.getByRole("list", { name: "Exact text to send" })).toContainText(
      "We open on Tuesday.",
    );
    expect(requests).toEqual([]);

    await dialog.getByRole("button", { name: "Send these turns" }).click();
    await expect(dialog.getByText("Stored by the service")).toBeVisible();
    expect(requests).toHaveLength(1);
    expect(requests[0]?.method).toBe("PUT");
    expect(JSON.parse(requests[0]?.body ?? "")).toEqual({
      turns: [{ role: "owner", text: "We open on Tuesday." }],
    });

    await dialog.getByRole("button", { name: "Close", exact: true }).last().click();
    await page.getByRole("button", { name: "More for this conversation" }).last().click();
    await page.getByRole("menuitem", { name: "Clear conversation", exact: true }).click();
    await page
      .getByRole("dialog", { name: "Clear this conversation?" })
      .getByRole("button", { name: "Clear conversation" })
      .click();
    await expect.poll(() => requests.length).toBe(2);
    expect(requests[1]).toEqual({ method: "DELETE", path: requests[0]?.path, body: "" });
    await openService();
    await expect(dialog.getByText("Removal confirmed")).toBeVisible();
  } finally {
    await new Promise<void>((resolve, reject) => memory.close((e) => (e ? reject(e) : resolve())));
  }
});
