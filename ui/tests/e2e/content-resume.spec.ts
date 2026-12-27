import { randomUUID } from "node:crypto";
import { join } from "node:path";
import { DatabaseSync } from "node:sqlite";
import AxeBuilder from "@axe-core/playwright";
import { test, expect } from "./fixtures";

test("stopping a provider check keeps the reference, and a different account cannot place another order", async ({
  page,
  app,
}, info) => {
  const ws = await app.workspace("Daybreak Studio");
  const db = new DatabaseSync(join(app.home, "chausar.sqlite"));
  const id = randomUUID();
  const receipt = randomUUID();
  const quote = {
    paid: true,
    provider: "fal",
    model: "studio-light",
    amount: { minor: 60, currency: "USD" },
    estimate: true,
    basis: "Estimate",
  };
  const now = Date.now();
  try {
    db.exec("PRAGMA busy_timeout=5000");
    db.prepare(
      `INSERT INTO receipts(id,workspace_id,tool,key,summary,request,state,response,attempts,created_at,updated_at)
        VALUES(?,?,'content.generate',?,'Daybreak launch film',?,'confirmed',?,1,?,?)`,
    ).run(
      receipt,
      ws,
      "content-gen:" + id,
      JSON.stringify({ model: quote.model, provider: quote.provider, quote }),
      JSON.stringify({ job_id: "daybreak-217" }),
      now,
      now,
    );
    db.prepare(
      `INSERT INTO content_generations(id,workspace_id,kind,provider,model,prompt,input,quote,state,provider_job_id,receipt_id,asset_ids,by,created_at,updated_at)
        VALUES(?,?,'video','fal','studio-light','A slow pan across our new coffee tins',?,?,'submitted','daybreak-217',?,'[]','owner',?,?)`,
    ).run(
      id,
      ws,
      JSON.stringify({ _account: "not-a-current-account" }),
      JSON.stringify(quote),
      receipt,
      now,
      now,
    );
  } finally {
    db.close();
  }
  await page.setViewportSize({ width: 1100, height: 720 });
  await app.open(page, "/content?view=generations", ws);
  const item = page.getByRole("listitem").filter({ hasText: "daybreak-217" });
  await expect(item).toContainText("does not cancel");
  await item.getByRole("button", { name: "Stop waiting" }).click();
  await expect(item).toContainText("Checks paused");
  await page.reload();
  await expect(item).toContainText("may still finish and charge");
  await expect(item).toContainText("0.60 USD");
  await expect(page.getByRole("heading", { name: "Estimates for finished work" })).toBeVisible();
  await expect(page.getByText(/Pending or interrupted · 1/)).toBeVisible();
  const resume = item.getByRole("button", { name: "Resume checks" });
  await expect(resume).toBeVisible();
  await page.screenshot({ path: info.outputPath("paused-job.png") });
  await page.setViewportSize({ width: 390, height: 844 });
  await resume.click();
  await expect(item).toContainText("account or server is unavailable");
  await expect(item).toContainText("Checks paused");
  await expect.poll(() => item.evaluate((el) => el.scrollWidth <= el.clientWidth + 1)).toBe(true);
  await page.screenshot({ path: info.outputPath("changed-account.png") });
  const axe = await new AxeBuilder({ page })
    .include("main")
    .withTags(["wcag2a", "wcag2aa", "wcag22aa"])
    .analyze();
  expect(axe.violations.map((v) => v.id)).toEqual([]);
  await expect(app.call("content.generations", {}, ws)).resolves.toMatchObject([
    { id, receipt_id: receipt, state: "paused", provider_job_id: "daybreak-217" },
  ]);
});
