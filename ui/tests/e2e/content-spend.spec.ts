import { randomUUID } from "node:crypto";
import { join } from "node:path";
import { DatabaseSync } from "node:sqlite";
import { expect, test } from "./fixtures";

test("real generation totals, receipts and limits stay distinct from estimates", async ({
  page,
  app,
}, info) => {
  const ws = await app.workspace("Owner charge review");
  // This fixture has no provider credentials. Seed only terminal history in the worker's throwaway DB.
  const db = new DatabaseSync(join(app.home, "chausar.sqlite"));
  const now = Date.now();
  try {
    db.exec("PRAGMA busy_timeout=5000");
    const receipt = randomUUID();
    const quote = {
      paid: true,
      provider: "fal",
      model: "illustration",
      amount: { minor: 20, currency: "USD" },
      estimate: true,
      basis: "Example estimate",
    };
    for (const [prompt, confirmed] of [
      ["Painted hills", true],
      ["Sunset", false],
    ] as const) {
      const id = randomUUID();
      const amount = { minor: 14, currency: "USD" };
      db.prepare(
        `INSERT INTO content_generations(
        id,workspace_id,kind,provider,model,prompt,input,quote,charge,state,receipt_id,asset_ids,by,created_at,updated_at)
        VALUES(?,?,'image','fal','illustration',?,'{}',?,?,'done',?,'[]','owner',?,?)`,
      ).run(
        id,
        ws,
        prompt,
        JSON.stringify(quote),
        confirmed ? JSON.stringify({ amount, source: "provider" }) : null,
        confirmed ? receipt : null,
        now,
        now,
      );
      if (confirmed)
        db.prepare(
          `INSERT INTO receipts(id,workspace_id,tool,key,summary,request,state,response,attempts,created_at,updated_at)
         VALUES(?,?,'content.generate',?,'Paid generation',?,'confirmed',?,1,?,?)`,
        ).run(
          receipt,
          ws,
          "content-gen:" + id,
          JSON.stringify({ quote }),
          JSON.stringify({ job_id: "fixture" }),
          now,
          now,
        );
    }
  } finally {
    db.close();
  }
  await page.setViewportSize({ width: 390, height: 830 });
  await app.open(page, "/content?view=generations", ws);
  const report = page.getByRole("region", { name: "Generation costs" });
  await expect(report).toContainText("0.14 USD");
  await expect(report).toContainText("0.20 USD");
  const button = (name: string) => page.getByRole("button", { name, exact: true });
  await button("Edit limit").click();
  await page.getByLabel("Paid pictures and videos per run").fill("3");
  await page
    .getByRole("checkbox", { name: "Limit open paid pictures and videos across this workspace" })
    .click();
  await expect(button("Save limit")).toBeDisabled();
  await page.getByLabel("Maximum open pictures and videos").fill("0");
  await button("Save limit").click();
  await expect(report).toContainText("Open paid pictures and videos in this workspace · 0 of 0");
  await page.reload();
  await expect(report).toContainText("Open paid pictures and videos in this workspace · 0 of 0");
  await expect(report).toContainText("Images and videos · 3");
  await button("Record charge").click();
  await page.getByLabel("Currency", { exact: true }).fill("INR");
  await page.getByLabel("Amount charged").fill("2.405");
  await expect(button("Save charge")).toBeDisabled();
  await page.getByLabel("Amount charged").fill("2.40");
  await button("Save charge").click();
  await expect(report).toContainText("2.40 INR");
  await expect(report).not.toContainText("0.20 USD");
  await expect(report).toContainText("0.14 USD");
  await expect(button("Edit charge")).toBeVisible();
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth)).toBe(true);
  await page.screenshot({ path: info.outputPath("costs.png") });
  await button("Receipt").click();
  const detail = page.getByRole("dialog");
  await expect(detail.getByText(/Charged .*0.14 USD/)).toBeVisible();
  await expect(detail.getByText(/Estimated .*0.20 USD/)).toBeVisible();
  await page.screenshot({ path: info.outputPath("receipt.png") });
});
