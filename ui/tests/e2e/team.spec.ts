import { DatabaseSync } from "node:sqlite";
import { expect, test } from "./fixtures";

type Approval = { id: string; actor: { kind: string; agent_id?: string } };
type Agent = { id: string; name: string };

/** Says that two agents had a hand in a request: the acting one first, as the engine keeps them. */
function handsOn(home: string, id: string, agents: string[]) {
  const db = new DatabaseSync(`${home}/chausar.sqlite`);
  db.exec("PRAGMA busy_timeout = 4000");
  db.prepare("UPDATE approvals SET agents=? WHERE id=?").run(JSON.stringify(agents), id);
  db.close();
}

for (const language of ["en", "hi"])
  test(`a request from two agents names both, and so does Always (${language})`, async ({ page, app }) => {
    const ws = await app.workspace(`Mogra Flowers ${language}`, { gemini: true });
    const helper = (await app.call("agents.create", { name: "Helper" }, ws)) as Agent;
    // One that imitates the owner is shown as an agent wherever it is named.
    const you = (await app.call("agents.create", { name: "You" }, ws)) as Agent;
    await app.open(page, "/", ws);
    await page.getByRole("textbox").first().fill("Make an advert for the garlands");
    await page.keyboard.press("Enter");
    // The title is in Hindi in Hindi (and says "gemini_images" in both), so it is found by the tool.
    const card = page.getByRole("article", { name: /Google Gemini images/ });
    await expect(card.getByText(/^Estimated .*0\.07/)).toBeVisible();
    await expect(card.getByRole("button", { name: "Approve order", exact: true })).toBeVisible();
    const [a] = (await app.call("approvals.list", {}, ws)) as Approval[];
    const lead = ((await app.call("agents.list", {}, ws)) as Agent[]).find((x) => x.name === "Chausar");
    handsOn(app.home, a?.id ?? "", [lead?.id ?? "", helper.id, you.id]);
    if (language === "hi")
      await page.evaluate(() => {
        const prefs = JSON.parse(localStorage.getItem("chausar.prefs") ?? "{}");
        localStorage.setItem("chausar.prefs", JSON.stringify({ ...prefs, language: "hi" }));
      });
    await page.reload();
    const line =
      language === "en"
        ? "Chausar (agent), for Helper, You (agent)"
        : "Chausar (एजेंट), Helper, You (एजेंट) के लिए";
    await expect(card.getByText(line)).toBeVisible();
    // The engine's reason is on the card itself, in the person's language.
    await expect(
      card.getByText(
        language === "en"
          ? "No standing permission covers this yet."
          : "अभी कोई स्थायी अनुमति इसे शामिल नहीं करती।",
      ),
    ).toBeVisible();
    await card.getByRole("button", { name: language === "en" ? "More" : "और", exact: true }).click();
    const always =
      language === "en"
        ? "Always allow when Helper, You (agent) asks Chausar"
        : "जब Helper, You (एजेंट) Chausar से कहे, हमेशा अनुमति दें";
    await expect(
      page.getByRole("menuitem", { name: new RegExp(always.replace(/[()]/g, "\\$&")) }),
    ).toBeVisible();
  });
