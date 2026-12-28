import type { Input, OpName, Output } from "@/contracts";
import { expect, test } from "./fixtures";

test.use({ viewport: { width: 1440, height: 960 } });

for (const language of ["en", "hi"] as const) {
  test(`${language}: review a lead, recover from a stale conversion and reopen its customer after restart`, async ({
    page,
    fresh,
  }) => {
    test.setTimeout(60_000);
    const hi = language === "hi";
    const workspace = await fresh.workspace("Elm Print fixture");
    const call = <N extends OpName>(op: N, input: Input<N>) =>
      fresh.call(op, input, workspace) as Promise<Output<N>>;
    const fields = {
      name: "Elm Print",
      source: "referral",
      company: "River Paper",
      email: "desk@elm.example",
      notes: "Blue samples",
    };
    const lead = await call("objects.create", { type: "lead", fields, state: "qualified" });
    const customers = () => call("objects.query", { type: "customer" });
    await page.addInitScript((prefs) => localStorage.setItem("chausar.prefs", JSON.stringify(prefs)), {
      language,
      lookedAround: [workspace],
    });
    await fresh.open(page, "/customers?state=lead", workspace);
    await page.getByRole("row", { name: /Elm Print/ }).click();
    const panel = page.getByRole("complementary", { name: hi ? "विवरण" : "Details" });
    const name = hi ? "ग्राहक बनाएँ" : "Convert to customer";
    const convert = panel.getByRole("button", { name, exact: true });
    const review = page.getByRole("dialog", { name: hi ? "इन्हें ग्राहक बनाएँ?" : "Move to Converted?" });
    const submit = review.getByRole("button", { name, exact: true });
    const cancel = review.getByRole("button", { name: hi ? "रद्द करें" : "Cancel" });
    await convert.click();
    await expect(review).toContainText(fields.email);
    await cancel.click();
    expect((await customers()).total).toBe(0);

    await convert.click();
    await call("objects.update", { id: lead.id, version: lead.version, fields: { notes: "Green samples" } });
    await expect(review).toContainText("Blue samples");
    await submit.click();
    await expect(review.getByRole("alert")).toContainText(
      hi ? "आपके खोलने के बाद यह रिकॉर्ड बदल गया।" : "This record changed since you opened it.",
    );
    expect((await customers()).total).toBe(0);
    await cancel.click();
    await expect(panel).toContainText("Green samples");
    await convert.click();
    await expect(review).toContainText("Green samples");
    await submit.click();
    await expect(review).toBeHidden();
    await expect(panel.getByText(hi ? "ग्राहक बने" : "Converted", { exact: true })).toBeVisible();
    await expect(convert).toHaveCount(0);
    const created = await customers();
    expect(created.total).toBe(1);
    const customer = created.rows![0]!;
    expect(customer.state).toBe("active");
    expect(customer.fields).toEqual({ name: fields.name, email: fields.email, notes: "Green samples" });
    await fresh.kill();
    await fresh.restart();
    await page.reload();
    const links = panel.getByRole("region", { name: hi ? "इनसे जुड़ा" : "Linked to" });
    await links.getByRole("button", { name: fields.name }).click();
    await expect(page).toHaveURL((url) => url.searchParams.get("panel") === "customer:" + customer.id);
    const sources = panel.getByRole("region", {
      name: hi ? "जुड़े हुए संभावित ग्राहक और उनके स्रोत" : "Linked leads and sources",
    });
    await expect(sources).toContainText(hi ? "सिफ़ारिश · River Paper" : "Referral · River Paper");
    await sources.getByRole("button", { name: fields.name }).click();
    await expect(page).toHaveURL((url) => url.searchParams.get("panel") === "entry:" + lead.id);
    await expect(links.getByRole("button", { name: fields.name })).toBeVisible();
    await expect(convert).toHaveCount(0);
    expect((await customers()).total).toBe(1);
  });
}
