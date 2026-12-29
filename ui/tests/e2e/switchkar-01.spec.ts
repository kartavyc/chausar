import type { Lead } from "../../src/contracts";
import { expect, test } from "./fixtures";

test("AC-005 shows the reasons for the score even beside a job title", async ({ page, app }) => {
  const ws = await app.workspace("Fictional hiring desk");
  await app.call(
    "careers.lead_submit",
    {
      name: "Meera Iyer",
      phone: "+447700900005",
      is_adult: true,
      form: {
        current_role: "Analyst",
        years: 5,
        switch: "same_field",
        linkedin: "https://www.linkedin.com/in/example-meera",
        why: "I want more responsibility on a larger team in the same field.",
      },
    },
    ws,
  );
  await app.call("careers.lead_score", {}, ws);
  const [lead] = (await app.call("careers.leads", {}, ws)) as Lead[];
  if (!lead) throw new Error("Expected the scored sign-up");
  expect(lead.grade).toBe("A");
  expect(lead.breakdown.length).toBeGreaterThan(0);
  await app.open(page, "/careers/people?show=signups", ws);
  const row = page.getByRole("listitem").filter({ hasText: "Meera Iyer" });
  await expect(row).toContainText("Score A");
  await expect(row.getByRole("button", { name: "Take on" })).toBeVisible();
  for (const reason of lead.breakdown) await expect(row).toContainText(reason);
});

test("AC-005 the offered Take on action works on a fresh sign-up without a playbook", async ({
  page,
  app,
}) => {
  const ws = await app.workspace("Independent hiring desk");
  await app.call("careers.lead_submit", { name: "Kabir Nair", phone: "+447700900015", is_adult: true }, ws);
  await app.open(page, "/careers/people?show=signups", ws);
  const row = page.getByRole("listitem").filter({ hasText: "Kabir Nair" });
  await row.getByRole("button", { name: "Take on" }).click();
  await expect.poll(() => app.call("careers.candidates", {}, ws)).toMatchObject([{ name: "Kabir Nair" }]);
});

test("AC-005 the owner can score in Hindi without inviting anyone", async ({ page, app }) => {
  const ws = await app.workspace("Fictional Hindi desk");
  await app.call(
    "careers.lead_submit",
    {
      name: "Meera Iyer",
      phone: "+447700900005",
      is_adult: true,
      form: { years: 5, city: "Pune" },
    },
    ws,
  );
  await page.addInitScript(() => localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi" })));
  await app.open(page, "/careers/people?show=signups", ws);
  await page.getByRole("button", { name: "नए साइन-अप को अंक दें" }).click();
  const row = page.getByRole("listitem").filter({ hasText: "Meera Iyer" });
  await expect(row).toContainText("अनुभव के साल: 2");
  await expect(row).toContainText("3 अंक");
  expect(await app.call("careers.candidates", {}, ws)).toEqual([]);
  await row.getByRole("button", { name: "लें" }).click();
  await expect.poll(() => app.call("careers.candidates", {}, ws)).toMatchObject([{ name: "Meera Iyer" }]);
});
