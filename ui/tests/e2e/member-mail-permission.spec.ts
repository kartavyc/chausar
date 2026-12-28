import type { Approval, Conversation, Me, Policy } from "../../src/contracts";
import { expect, test } from "./fixtures";
import { standInMail } from "./mail-stand-in";
import { pairMember } from "./pair-member";

test("the owner grants one device review of pending mail and revokes it without sending", async ({
  app,
  page,
}) => {
  test.setTimeout(60_000);
  const workspace = await app.workspace("Fictional proof desk");
  const member = await pairMember(app, workspace);
  const peer = await pairMember(app, workspace);
  const { device_id } = (await member.call("people.me", {}, workspace)) as Me;
  if (!device_id) throw new Error("Missing paired device");
  const op = (name: string, input: object) => app.call(name, input, workspace);
  const mail = await standInMail();
  try {
    const address = "proofs@studio.test";
    const { connection_id } = (await op("connections.start", {
      connector: "mail",
      config: { plain: true },
      values: mail.values(address),
    })) as { connection_id: string };
    const input = {
      channel: "mail",
      from: { connection_id },
      to: "reader@example.test",
      subject: "Proof",
      text: "Check the title.",
      key: "desk-proof",
    };
    const when = "Prepare the proof email for review.";
    app.ai.turns.push({
      when,
      steps: [() => ({ tool: { name: "inbox.send", input } }), () => ({ text: "Review the proof." })],
    });
    const chat = (await op("conversations.create", { title: "Print proofs" })) as Conversation;
    await op("messages.send", { conversation_id: chat.id, text: when });
    const pending = () => op("approvals.list", { state: "pending" }) as Promise<Approval[]>;
    await expect.poll(pending).toMatchObject([{ tool: "inbox.send" }]);
    const { id } = (await pending())[0]!;
    const offered = (reader: typeof member) => reader.call("approvals.mail_confirmation", { id }, workspace);
    expect(await offered(member)).toBeNull();

    await app.open(page, "/permissions", workspace);
    const section = page.getByRole("region", { name: "Member email review" });
    const review = section.getByRole("button", { name: "Review email access" });
    await expect(review).toBeDisabled();
    await section.getByRole("combobox", { name: "Member device" }).click();
    await expect(page.getByRole("option")).toHaveCount(2);
    await page.getByRole("option").filter({ hasText: device_id }).click();
    await expect(review).toBeDisabled();
    await section.getByRole("combobox", { name: "Sending mailbox" }).click();
    await page.getByRole("option").filter({ hasText: connection_id }).click();
    await review.click();
    const grant = page.getByRole("dialog", { name: "Allow this device to approve emails?" });
    for (const detail of [device_id, address, connection_id, "emails to anyone, one at a time"]) {
      await expect(grant).toContainText(detail);
    }
    await grant.getByRole("button", { name: "Cancel" }).click();
    expect(await offered(member)).toBeNull();
    await review.click();
    await grant.getByRole("button", { name: "Allow email approvals" }).click();
    await expect(grant).toHaveCount(0);
    await expect(review).toBeDisabled();
    const rules = async () =>
      ((await op("permissions.list", {})) as Policy[]).filter((p) =>
        p.scope.tools?.includes("approvals.confirm_mail"),
      );
    expect(await rules()).toMatchObject([
      {
        origin: "owner",
        rule: "allow",
        enabled: true,
        workspace_id: workspace,
        scope: {
          tools: ["approvals.confirm_mail"],
          effects: ["send"],
          connectors: ["mail"],
          object_ids: [device_id, connection_id, address],
        },
      },
    ]);
    expect(await offered(member)).toMatchObject({
      id,
      state: "pending",
      facts: { account: expect.stringContaining(address), recipient: input.to },
    });
    expect(await offered(peer)).toBeNull();

    await page.reload();
    const revoke = section.getByRole("button", { name: "Revoke email approvals" });
    await revoke.click();
    const removal = page.getByRole("dialog", { name: "Revoke email approvals?" });
    for (const detail of [device_id, address, connection_id]) await expect(removal).toContainText(detail);
    await removal.getByRole("button", { name: "Cancel" }).click();
    expect(await offered(member)).toMatchObject({ id });
    await revoke.click();
    await removal.getByRole("button", { name: "Revoke email approvals" }).click();
    await expect(removal).toHaveCount(0);
    await expect(revoke).toHaveCount(0);
    expect(await rules()).toEqual([]);
    expect(await offered(member)).toBeNull();
    expect(await pending()).toMatchObject([{ id }]);
    expect(mail.sent).toHaveLength(0);
  } finally {
    await mail.stop();
  }
});
