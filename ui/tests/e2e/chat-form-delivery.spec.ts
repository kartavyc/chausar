import type { Conversation, Message } from "../../src/contracts";
import { expect, test } from "./fixtures";

test("reviewed form edits reach the model as an explicit reply to the original message", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Parcel room");
  const chat = (await app.call("conversations.create", { title: "Packing" }, ws)) as Conversation;
  const prompt = "Collect the shipping details.";
  const form = {
    title: "Shipping instructions",
    fields: [
      { id: "label", label: "Parcel label", kind: "text", required: true },
      { id: "route", label: "Route", kind: "segmented", options: ["Road", "Rail"], value: "Road" },
      { id: "marks", label: "Marks", kind: "multi_select", options: ["Upright", "Keep dry"] },
    ],
  };
  const label = "Violet samples";
  const reply = [
    "> Shipping instructions",
    "> Parcel label: " + label,
    "> Route: Rail",
    "> Marks: Keep dry",
  ].join("\n");
  const done = "The rail shipment notes are ready.";
  app.ai.turns.push(
    { when: prompt, steps: [() => ({ text: "```form\n" + JSON.stringify(form) + "\n```" })] },
    { when: reply, steps: [() => ({ text: done })] },
  );
  const history = () => app.call("messages.list", { conversation_id: chat.id }, ws) as Promise<Message[]>;
  await app.open(page, "/chat/" + chat.id, ws);
  const box = page.locator("textarea[data-message]").last();
  await box.fill(prompt);
  await box.press("Enter");
  await page.getByLabel("Parcel label", { exact: true }).fill(label);
  await page.getByRole("radio", { name: "Rail", exact: true }).click();
  await page.getByRole("checkbox", { name: "Keep dry" }).check();
  await page.getByRole("button", { name: "Reply to this in draft" }).click();
  await expect(box).toHaveValue(reply + "\n\n");
  const before = await history();
  expect(before).toHaveLength(2);
  const original = before.find((m) => m.sender.kind === "agent")!;
  expect(original.state).toBe("complete");
  await box.press("Enter");
  await expect(page.getByText(done, { exact: true })).toBeVisible();
  const after = await history();
  expect(after).toHaveLength(4);
  const sent = after.filter((m) => m.reply_to === original.id);
  expect(sent).toHaveLength(1);
  expect(sent[0]).toMatchObject({ sender: { kind: "owner" }, parts: [{ type: "text", text: reply }] });
  const response = after.find((m) => m.sender.kind === "agent" && m.id !== original.id)!;
  expect(response.run_id).toBeTruthy();
  expect(response.run_id).not.toBe(original.run_id);
  expect(after.find((m) => m.id === original.id)).toEqual(original);
});
