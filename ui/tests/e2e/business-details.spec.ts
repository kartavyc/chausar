/**
 * The business's own details, from the owner's side: a bill is asked for them, the note says so
 * and has a button to Settings, the owner fills them in (the GSTIN judged as it is typed) and the
 * bill is made. Set OUT to keep the pictures (docs/verification/business-details/).
 */
import { join } from "node:path";
import { mkdirSync } from "node:fs";
import type { Page } from "@playwright/test";
import { expect, test } from "./fixtures";
import { standInMail } from "./mail-stand-in";

const root = new URL("../../../", import.meta.url).pathname;
const out = process.env.OUT;
// The engine answers as JSON; this test reads it by name.
// oxlint-disable-next-line no-explicit-any
type Any = Record<string, any>;

async function look(page: Page, name: string) {
  if (!out) return;
  mkdirSync(out, { recursive: true });
  for (const [width, height] of [
    [1440, 900],
    [390, 844],
  ] as const) {
    await page.setViewportSize({ width, height });
    await page.waitForTimeout(300);
    await page.screenshot({ path: join(out, `${name}-${width}.png`) });
    expect
      .soft(await page.evaluate(() => document.body.scrollWidth), `${name} ${width}`)
      .toBeLessThanOrEqual(width);
  }
  await page.setViewportSize({ width: 1440, height: 900 });
}

test("a bill asks for the business's details, the owner gives them, and the bill is made", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Tidy Books Test");
  const call = (op: string, input: Any = {}) => app.call(op, input, ws) as Promise<Any>;
  const path = join(root, "crates/market/tests/fixtures/tidy-books");
  const desk = await standInMail();
  try {
    const mailbox = (await call("connections.start", {
      connector: "mail",
      config: { plain: true, poll_seconds: 5 },
      values: desk.values("desk@tidybooks.example"),
    })) as Any;
    const answers = {
      business_name: "Tidy Books Test",
      monthly_fee: "3000",
      setup_fee: "1000",
      hourly_rate: "800",
      success_share: "5",
      tax_rate: "18",
      tax_treatment: "igst",
      service_code: "998221",
      reverse_charge: false,
      desk_mailbox: mailbox.connection_id,
      part_months: "full",
    };
    const preview = await call("playbooks.preview", { path, answers });
    const installed = await call("playbooks.install", { path, answers, fingerprint: preview.fingerprint });
    const installation = installed.installation as string;

    // A client who can be billed; the business itself has given no details yet.
    const org = await call("objects.create", {
      type: "organisation",
      fields: { name: "Asha Stores", address: "9 Market Road, Pune 411002", region: "Maharashtra" },
    });
    const client = await call("objects.create", {
      type: "tb_client",
      fields: { name: "Asha Stores", plan: "monthly", customer: org.id },
    });
    await call("objects.move", { id: client.id, event: "start" });
    const last = new Date();
    last.setUTCDate(1);
    last.setUTCMonth(last.getUTCMonth() - 1);
    const period = last.toISOString().slice(0, 7);

    const first = await call("playbooks.bill", { installation, period });
    expect(first.installations[0].drafts).toEqual([]);
    expect(JSON.stringify(first.installations[0].needs)).toContain("GSTIN");

    // The note is on the home screen, and its button leads to the Workspace settings.
    await app.open(page, "/", ws);
    await expect(page.getByText("Your details are needed before the first bill")).toBeVisible();
    await look(page, "note");
    await page.getByRole("button", { name: "Add your business details" }).click();
    await expect(page).toHaveURL(/\/settings\/workspace/);
    const section = page.getByRole("region", { name: "Your business" });
    await expect(section).toBeVisible();

    // A wrong GSTIN is said to be wrong, in words, and nothing is saved.
    const gstin = section.getByLabel("GSTIN");
    await gstin.fill("27AAPFU0939F1ZX");
    await expect(section.getByText("This is not a valid GSTIN. Check each character.")).toBeVisible();
    await look(page, "gstin-wrong");
    // Window layout changes must preserve the unsaved value even without screenshots.
    await page.setViewportSize({ width: 390, height: 844 });
    await expect(page.getByRole("heading", { name: "Workspace", exact: true, level: 1 })).toBeVisible();
    await expect(gstin).toHaveValue("27AAPFU0939F1ZX");
    await page.setViewportSize({ width: 1440, height: 900 });
    await expect(page.getByRole("heading", { name: "Settings", exact: true, level: 1 })).toBeVisible();
    await expect(gstin).toHaveValue("27AAPFU0939F1ZX");
    await gstin.blur();
    expect(
      ((await call("workspaces.list")) as unknown as Any[]).find((w) => w.id === ws)!.settings.gstin,
    ).toBeUndefined();

    // The right details are saved; the GSTIN gives the state.
    await section.getByLabel("Address").fill("3 Mill Lane, Bengaluru 560001");
    await section.getByLabel("Address").blur();
    const details = async () =>
      ((await call("workspaces.list")) as unknown as Any[]).find((w) => w.id === ws)!.settings;
    await expect.poll(async () => (await details()).address).toBe("3 Mill Lane, Bengaluru 560001");
    expect((await details()).gstin).toBeUndefined();
    await expect(gstin).toHaveValue("27AAPFU0939F1ZX");
    await page.reload();
    await expect(gstin).toHaveValue("");
    await expect(section.getByLabel("Address")).toHaveValue("3 Mill Lane, Bengaluru 560001");
    await gstin.fill("29ZZZZZ9999Z1Z4");
    await expect(section.getByText("Karnataka")).toBeVisible();
    await gstin.blur();
    await expect
      .poll(
        async () => ((await call("workspaces.list")) as unknown as Any[]).find((w) => w.id === ws)!.settings,
      )
      .toMatchObject({
        address: "3 Mill Lane, Bengaluru 560001",
        gstin: "29ZZZZZ9999Z1Z4",
        state: "Karnataka",
      });
    await look(page, "filled");

    // Now the bill is no longer held for them.
    const again = await call("playbooks.bill", { installation, period });
    expect(again.installations[0].problems).toEqual([]);
    // Nothing is held back for details any more. (The month's draft itself needs a client who was
    // active in that month, which only a clock that moves can give; crates/market/tests/billing.rs
    // drafts it, with these details on it.)
    expect(again.installations[0].needs).toBeUndefined();
  } finally {
    await desk.stop();
  }
});
