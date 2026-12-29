import { waiting } from "./careers-story";
import { expect, test } from "./fixtures";

test("Today replaces employer interest with the current owner reminder after confirmation", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Interview reminders");
  const { person, role } = await waiting(app.call, ws);
  const call = (op: string, input: unknown) => app.call(op, input, ws);
  const statement = async (text: string) => {
    const { id } = (await call("careers.statement_add", { candidate_id: person, kind: "call", text })) as {
      id: string;
    };
    return { statement_id: id, quote: text };
  };
  await call("careers.reply_read", { opportunity_id: role, intent: "interested" });
  await app.open(page, "/careers", ws);
  const today = page.locator("main").first();
  const interest = today.getByText("Orbit Labs wants to talk about Product Manager.");
  await expect(interest).toBeVisible();
  const starts_at = Math.floor(Date.now() / 60_000) * 60_000 + 3 * 86_400_000;
  const slot = { starts_at, ends_at: starts_at + 30 * 60_000 };
  await call("careers.availability_set", {
    candidate_id: person,
    slots: [slot],
    ...(await statement("I can do that time")),
  });
  const { interview } = (await call("careers.interview_propose", {
    opportunity_id: role,
    slots: [slot],
  })) as { interview: { id: string } };
  await call("careers.interview_schedule", {
    id: interview.id,
    ...slot,
    reference: { source: "email", id: "invite", dated: Date.now() - 1000 },
  });
  await call("careers.interview_confirm", { id: interview.id, ...(await statement("Yes")) });
  const reminder = "Call Aarav to rehearse the Orbit Labs interview";
  const set = async (on: string, text: string) => {
    const saved = await call("careers.candidate_waiting", { id: person, on, for: text });
    expect(saved).toMatchObject({ waiting_on: on, waiting_for: text });
  };
  await set("us", reminder);
  await page.reload();
  await expect(today.getByText(reminder, { exact: true })).toHaveCount(1);
  await expect(today.getByText("1 waiting for us")).toBeVisible();
  await expect(interest).toHaveCount(0);
  await expect(today.getByText("1 interviewing")).toHaveCount(0);
  await today.getByRole("listitem").filter({ hasText: reminder }).getByRole("link").click();
  await expect(page).toHaveURL(new RegExp("/careers/people/" + person));
  await page.goto(app.url + "/careers");
  await expect(today.getByText(reminder)).toBeVisible();
  await set("candidate", reminder);
  await expect(today.getByText("1 waiting for them")).toBeVisible();
  await expect(today.getByText(reminder)).toHaveCount(0);
  await set("us", "   ");
  await expect(today.getByText("1 waiting for us")).toBeVisible();
  await expect(today.getByRole("link", { name: "Aarav Kulkarni", exact: true })).toHaveCount(0);
  await set("us", reminder);
  await page.evaluate(() => {
    const prefs = JSON.parse(localStorage.getItem("chausar.prefs") ?? "{}");
    localStorage.setItem("chausar.prefs", JSON.stringify({ ...prefs, language: "hi" }));
  });
  await page.reload();
  await expect(today.getByText("1 हमारे इंतज़ार में")).toBeVisible();
  await expect(today.getByText(reminder, { exact: true })).toHaveCount(1);
  await call("careers.candidate_pause", { id: person, why: "Away for the week" });
  await expect(today.getByText(reminder)).toHaveCount(0);
});
