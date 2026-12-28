import { expect, test } from "./fixtures";

test("new tabs use only a granted profile and never switch silently after access is revoked", async ({
  app,
  page,
}, info) => {
  const ws = await app.workspace("Rainfall Books");
  const { id: agent } = (await app.call("agents.create", { name: "Uma", tools: ["objects.query"] }, ws)) as {
    id: string;
  };
  const { id: other } = (await app.call("agents.create", { name: "Kavi" }, ws)) as { id: string };
  const { id } = (await app.call("browser.profile_create", { name: "Shared", headless: true }, ws)) as {
    id: string;
  };
  const access = (agents: string[]) => app.call("browser.profile_agents", { id, agents }, ws);
  const read = () => app.call("browser.profile_default", { agent }, ws);
  await access([other]);
  await app.open(page, "/agents/" + agent + "?tab=may", ws);
  const region = page.getByRole("region", { name: "Browser profile", exact: true });
  const profile = region.getByRole("combobox", { name: "Default for new tabs" });
  const save = region.getByRole("button", { name: "Save profile" });
  await expect(profile).toHaveText("Shared");
  await profile.click();
  await expect(page.getByRole("option")).toHaveCount(2);
  await page.keyboard.press("Escape");
  await expect(page.getByRole("listbox")).toBeHidden();
  await access([agent, other]);
  await profile.click();
  const label = "Named · Shared · " + id.slice(-6);
  await page.getByRole("option", { name: label, exact: true }).click();
  await expect(region.getByText("2 agents have access to this profile.")).toBeVisible();
  expect(await read()).toEqual({ choice: "shared", available: true });
  await save.click();
  await expect(save).toHaveCount(0);
  expect(await read()).toEqual({ choice: id, available: true });
  expect(await app.call("browser.profile_default", { agent: other }, ws)).toEqual({
    choice: "shared",
    available: true,
  });
  expect(await app.call("agents.get", { id: agent }, ws)).toMatchObject({ tools: ["objects.query"] });
  await page.reload();
  await expect(profile).toHaveText(label);
  await access([other]);
  await expect(profile).toHaveText("Profile unavailable");
  await expect(region.getByRole("alert")).toContainText("The saved profile is unavailable");
  expect(await read()).toEqual({ choice: id, available: false });
  await page.setViewportSize({ width: 390, height: 820 });
  await region.evaluate((el) => el.scrollIntoView({ block: "center" }));
  await page.screenshot({ path: info.outputPath("browser-default-missing-390.png") });
  await profile.click();
  await page.getByRole("option", { name: "Separate profile for this agent" }).click();
  await save.click();
  await expect(region.getByRole("alert")).toHaveCount(0);
  await expect(save).toHaveCount(0);
  expect(await read()).toEqual({ choice: "own", available: true });
  expect(await app.call("browser.profiles", {}, ws)).toMatchObject([{ id, agents: [other] }]);
  await region.getByRole("link", { name: "Manage profiles" }).click();
  await expect(page.getByRole("button", { name: "New profile" })).toBeVisible();
});

test("changing a profile elsewhere or removing a pending grant cannot overwrite the new default", async ({
  app,
  page,
}, info) => {
  const ws = await app.workspace("Dispatch");
  const { id: agent } = (await app.call("agents.create", { name: "Parul" }, ws)) as { id: string };
  const { id } = (await app.call("browser.profile_create", { name: "Customer desk" }, ws)) as { id: string };
  await app.call("browser.profile_agents", { id, agents: [agent] }, ws);
  await app.open(page, "/agents/" + agent, ws);
  await page.getByRole("radio", { name: "Preferences" }).click();
  const region = page.getByRole("region", { name: "Browser profile", exact: true });
  const profile = region.getByRole("combobox", { name: "Default for new tabs" });
  const save = region.getByRole("button", { name: "Save profile" });
  const named = async () => {
    await profile.click();
    await page.getByRole("option", { name: /Customer desk/ }).click();
    await expect(save).toBeEnabled();
  };
  await named();
  await expect(region.getByText("Saved default · Shared")).toBeVisible();
  await region.evaluate((el) => el.scrollIntoView({ block: "center" }));
  await page.screenshot({ path: info.outputPath("browser-default-granted.png") });
  await app.call("browser.profile_default_set", { agent, expected: "shared", choice: "own" }, ws);
  await expect(region.getByRole("alert")).toContainText("changed elsewhere");
  await expect(save).toHaveCount(0);
  await region.getByRole("button", { name: "Show current choice" }).click();
  await expect(profile).toHaveText("Separate profile for this agent");
  await named();
  await app.call("browser.profile_agents", { id, agents: [] }, ws);
  await expect(region.getByRole("alert")).toContainText("Access changed");
  await expect(save).toHaveCount(0);
  await region.getByRole("button", { name: "Cancel" }).click();
  await expect(profile).toHaveText("Separate profile for this agent");
  expect(await app.call("browser.profile_default", { agent }, ws)).toEqual({
    choice: "own",
    available: true,
  });
});

test("a teammate sees tool restrictions without loading the owner's browser choices", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Shared office");
  const { id } = (await app.call("agents.create", { name: "Tanu" }, ws)) as { id: string };
  const { code } = (await app.call("devices.pair_start", {
    name: "Desk",
    role: "member",
    workspaces: [ws],
  })) as { code: string };
  const reply = await fetch(app.url + "/api/pair", {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ code, name: "Desk" }),
  });
  const { ok } = (await reply.json()) as { ok: { token: string } };
  await page.addInitScript(
    ([host, workspace]) => localStorage.setItem("chausar.workspace", JSON.stringify({ [host]: workspace })),
    [new URL(app.url).host, ws] as const,
  );
  const reads: string[] = [];
  page.on("websocket", (s) =>
    s.on("framesent", ({ payload }) => {
      if (String(payload).includes('"browser.profile_default"')) reads.push(String(payload));
    }),
  );
  await page.goto(app.url + "/#token=" + ok.token);
  await page.goto(app.url + "/agents/" + id + "?tab=may");
  await expect(page.getByText("Only the owner can change this.")).toBeVisible();
  await expect(page.getByRole("region", { name: "Browser profile", exact: true })).toHaveCount(0);
  await page.goto(app.url + "/agents/" + id + "?tab=preferences");
  await expect(page.getByText("Only the owner can change this.")).toBeVisible();
  await expect(page.getByRole("radio", { name: "Preferences" })).toHaveCount(0);
  await expect(page.getByRole("region", { name: "Reply voices" })).toHaveCount(0);
  expect(reads).toEqual([]);
});
