import { expect, test } from "./fixtures";

type Message = { id: string; sender: { kind: string } };

test("words said in one conversation can be found there, and its pinned messages listed", async ({
  page,
  app,
}) => {
  const ws = await app.workspace("Gulmohar Florist");
  const c = (await app.call("conversations.create", {}, ws)) as { id: string };
  const other = (await app.call("conversations.create", {}, ws)) as { id: string };
  await app.call(
    "messages.send",
    { conversation_id: c.id, text: "Order forty marigold garlands for Sunday. The van comes at nine" },
    ws,
  );
  await app.call("messages.send", { conversation_id: other.id, text: "Marigold prices elsewhere" }, ws);
  const said = (await app.call("messages.list", { conversation_id: c.id }, ws)) as Message[];
  const van = said.find((m) => m.sender.kind === "owner");
  await app.call("messages.pin", { id: van?.id, pinned: true }, ws);
  await app.open(page, `/chat/${c.id}`, ws);

  await page.getByRole("button", { name: "Find in this conversation" }).click();
  const find = page.getByRole("dialog", { name: "Find in this conversation" });
  await page.keyboard.type("marigold");
  await expect(find.getByRole("listitem")).toHaveCount(1);
  await expect(find.getByText("elsewhere")).toHaveCount(0);
  await find.getByRole("link").first().click();
  await expect(find).toBeHidden();
  await expect(page).toHaveURL(/\?message=/);

  await page.getByRole("button", { name: "Pinned messages" }).click();
  const pins = page.getByRole("dialog", { name: "Pinned messages" });
  await expect(pins.getByRole("listitem")).toHaveCount(1);
  await expect(pins.getByText(/The van comes at nine/)).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(pins).toBeHidden();
  await expect(page.getByRole("button", { name: "Pinned messages" })).toBeFocused();
});
