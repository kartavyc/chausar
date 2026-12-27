import { expect, test } from "./fixtures";
import { caller } from "./seed";

test("Privacy offers keyboard discovery to the owner and keeps both operations closed to a viewer", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Desk cleanup fixture");
  await page.addInitScript(() => localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi" })));
  await app.open(page, "/settings/privacy", ws);
  const title = "उम्मीदवारों का डेटा मिटाने की पिछली प्रक्रियाएँ";
  const cleanup = page.getByRole("region", { name: title });
  const discover = cleanup.getByRole("button", { name: "रिकॉर्ड ढूँढें" });
  await discover.focus();
  await discover.press("Enter");
  await expect(cleanup.getByText("सफ़ाई के लिए कोई योग्य संग्रहित डेस्क रिकॉर्ड नहीं मिला।")).toBeVisible();
  await expect(cleanup.locator("p[tabindex='-1']")).toBeFocused();

  const name = "Desk viewer fixture";
  const { code } = (await app.call("devices.pair_start", { name, role: "viewer", workspaces: [ws] })) as {
    code: string;
  };
  const response = await fetch(app.url + "/api/pair", {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ code, name }),
  });
  const { ok } = (await response.json()) as { ok: { token: string } };
  const viewer = caller(app.url, ok.token);
  const { may } = (await viewer("people.me", {}, ws)) as { may: string[] };
  for (const [op, input] of [
    ["playbooks.list_departing_client_erasures", {}],
    ["playbooks.finish_departing_client_erasure", { record: "obj_fixture_42" }],
  ] as const) {
    expect(may).not.toContain(op);
    await expect(viewer(op, input, ws)).rejects.toThrow(/Your role on this Chausar does not allow/);
  }
  await page.goto(app.url + "/#token=" + ok.token);
  await page.goto(app.url + "/settings/privacy");
  await expect(page.getByRole("switch").first()).toBeVisible();
  await expect(cleanup).toHaveCount(0);
});
