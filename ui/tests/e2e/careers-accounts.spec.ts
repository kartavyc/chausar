import { standInPhone } from "./phone-stand-in";
import { expect, test } from "./fixtures";

test("the job search owner can tell chat access, direct messaging and the interview calendar apart", async ({
  app,
  page,
}, info) => {
  const ws = await app.workspace("Calendar check");
  // Simulate the direct account list only. No provider tokens or network probes.
  const direct = (connector: string, state = "ready", id = connector) => ({
    id,
    connector,
    state,
    account: { id, name: "Practice" },
    orphaned: false,
  });
  let accounts = [direct("gmail", "signing_in"), direct("whatsapp", "expired")];
  const attempted: string[] = [];
  await page.routeWebSocket(/.*/, (socket) => {
    const host = socket.connectToServer();
    socket.onMessage((msg) => {
      const f = JSON.parse(String(msg));
      if (f.op === "connections.list") return socket.send(JSON.stringify({ id: f.id, ok: accounts }));
      if (
        ["connections.start", "connections.test", "mcp.app_linked", "inbox.send", "calendar.book"].includes(
          f.op,
        )
      )
        attempted.push(f.op);
      host.send(msg);
    });
    host.onMessage((msg) => socket.send(msg));
  });
  await app.open(page, "/careers", ws);
  const details = page.locator("details").filter({ hasText: "Messages and calendar" });
  await expect(details.getByText("Email · Check setup")).toBeVisible();
  await expect(details.getByText("WhatsApp · Check setup")).toBeVisible();
  await details.locator("summary").click();
  await expect(details.getByText(/Composio connects apps for chat/)).toBeVisible();
  await expect(details.getByText("Interview calendar · Chausar")).toBeVisible();
  await details.getByRole("button", { name: "Gmail", exact: true }).click();
  await expect(page.getByRole("button", { name: "Set up Gmail sync" })).toBeVisible();
  accounts = [direct("gmail"), direct("whatsapp"), direct("gcal")];
  await page.goto(app.url + "/careers/messages");
  await details.locator("summary").click();
  await expect(details.getByText("Email · Connected")).toBeVisible();
  await expect(details.getByText("WhatsApp · Connected")).toBeVisible();
  await expect(details.getByText("Optional calendar · Connected")).toBeVisible();
  await expect(details.getByText(/does not copy interviews/)).toBeVisible();
  await page.setViewportSize({ width: 390, height: 844 });
  await page.screenshot({ path: info.outputPath("accounts.png") });
  accounts = [direct("gmail"), direct("gmail", "ready", "second"), { ...direct("whatsapp"), orphaned: true }];
  await page.reload();
  await expect(details.getByText("Email · Multiple accounts")).toBeVisible();
  await expect(details.getByText("WhatsApp · Not connected")).toBeVisible();
  expect(attempted).toEqual([]);
});

test("an open service desk follows direct WhatsApp sign-in without a refresh", async ({ app, page }) => {
  const ws = await app.workspace("Desk sign-in");
  await app.open(page, "/careers", ws);
  await expect(page.getByText("WhatsApp · Not connected")).toBeVisible();
  const phone = await standInPhone();
  try {
    await phone.connect((op, input) => app.call(op, input, ws), app.url);
    await expect(page.getByText("WhatsApp · Connected")).toBeVisible();
    await expect(page.getByText("Email · Not connected")).toBeVisible();
  } finally {
    await phone.stop();
  }
});
