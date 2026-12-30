import type { Agent, ScriptAccess } from "../../src/contracts";
import { expect, test } from "./fixtures";

test("a single agent can opt out of the host default and return to it after restart", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Pearl print shop");
  const create = (name: string) => app.call("agents.create", { name }, ws) as Promise<Agent>;
  const a = await create("Order planner");
  const b = await create("Price reviewer");
  const setting = (agent: Agent) =>
    app.call("agents.script_access", { agent_id: agent.id }, ws) as Promise<ScriptAccess>;
  const states = async () => Promise.all([a, b].map(async (agent) => (await setting(agent)).effective_on));
  const choose = async (name: string, value: string) => {
    const label = page.getByRole("combobox", { name, exact: true });
    await label.click();
    await page.getByRole("option", { name: value, exact: true }).click();
    await expect(label).toHaveText(value);
  };
  await page.addInitScript(
    ({ url, token }) => {
      Object.assign(window, { __CHAUSAR__: { url, token, platform: "desktop" } });
    },
    { url: app.url, token: app.token },
  );
  const profile = "/agents/" + a.id + "?tab=preferences";
  await app.open(page, "/settings/servers", ws);
  await expect(page.getByText(/Turning this off stops active script tasks/)).toBeVisible();
  await choose("Local scripts by default on this server", "Off");
  await expect.poll(states).toEqual([false, false]);
  await expect(page.getByText(/Turning this on lets existing keys/)).toBeVisible();
  await expect(page.getByText(/Turning this off stops active script tasks/)).toHaveCount(0);
  await page.goto(app.url + profile);
  await choose("Local scripts for this agent", "On");
  await expect.poll(states).toEqual([true, false]);
  await app.kill();
  await app.restart();
  await expect.poll(states).toEqual([true, false]);
  await page.addInitScript(() => localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi" })));
  await app.open(page, profile, ws);
  await expect(page.getByText(/बंद करने पर चल रही स्क्रिप्ट/)).toBeVisible();
  await choose("इस एजेंट के लिए स्थानीय स्क्रिप्ट", "सर्वर की डिफ़ॉल्ट सेटिंग · बंद");
  await expect.poll(states).toEqual([false, false]);
  await expect(page.getByText(/चालू करने पर मौजूदा कुंजियाँ/)).toBeVisible();
  await expect.poll(async () => (await setting(a)).choice).toBe("default");
});
