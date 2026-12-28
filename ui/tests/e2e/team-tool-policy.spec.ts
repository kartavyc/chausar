import { randomUUID } from "node:crypto";
import { writeFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import type { DeviceTeam, McpServer } from "../../src/contracts";
import { expect, KEYS, test } from "./fixtures";

test("the owner reviews and changes a saved team's offered tools", async ({ fresh, page, browser }, info) => {
  await fresh.call("providers.connect", { id: "openai", key: KEYS.good, base_url: fresh.ai.url });
  const local = await fresh.workspace("Independent studio");
  const team = (await fresh.call(
    "devices.team_create",
    {
      id: randomUUID(),
      shared: { name: "Shared workshop" },
      first_name: "Fictional one",
      first: { name: "Personal one" },
      second_name: "Fictional two",
      second: { name: "Personal two" },
    },
    local,
  )) as DeviceTeam;
  const listing = info.outputPath("listing.json");
  writeFileSync(
    listing,
    JSON.stringify({ tools: ["lookup", "post"].map((name) => ({ name, inputSchema: { type: "object" } })) }),
  );
  const script = fileURLToPath(
    new URL("../../../crates/connect/tests/fixtures/mcp_shelf.py", import.meta.url),
  );
  const server = (await fresh.call(
    "mcp.add",
    {
      name: "Desk",
      transport: { kind: "stdio", command: "python3", args: [script, listing, info.outputPath("log")] },
    },
    local,
  )) as McpServer;
  const checked = (await fresh.call("mcp.test", { id: server.id }, local)) as McpServer;
  await fresh.call(
    "mcp.offer_create",
    {
      id: server.id,
      tools: checked.tools.map(({ name, definition }) => ({ name, definition })),
      workspaces: [team.shared_id, team.first_id],
      future: false,
    },
    local,
  );
  await fresh.open(page, "/connections", team.shared_id);
  const section = page.getByRole("region", { name: "Team tool limits" });
  await section.getByText("Desk", { exact: true }).click();
  let dialog = page.getByRole("dialog", { name: "Review team tools for Desk" });
  await dialog.getByRole("checkbox", { name: "Allow the full fixed offer" }).uncheck();
  await dialog.getByRole("checkbox", { name: "post", exact: true }).uncheck();
  await dialog.getByRole("button", { name: "Save team limit" }).click();
  await expect(section.getByText("1 tool choices")).toBeVisible();
  const policies = (await fresh.call("mcp.team_tool_policies", {}, team.first_id)) as {
    id: string;
    team_id: string;
    version: string;
    selected: { name: string; definition: string }[] | null;
  }[];
  expect(policies[0]?.selected?.map((x) => x.name)).toEqual(["lookup"]);
  await section.getByText("Desk", { exact: true }).click();
  dialog = page.getByRole("dialog", { name: "Review team tools for Desk" });
  await fresh.call(
    "mcp.set_team_tools",
    { team_id: team.id, id: policies[0]!.id, seen: policies[0]!.version, tools: [] },
    team.first_id,
  );
  await dialog.getByRole("button", { name: "Save team limit" }).click();
  await expect(dialog.getByRole("button", { name: "Review latest team limits" })).toBeVisible();
  await dialog.getByRole("button", { name: "Review latest team limits" }).click();
  await expect(dialog.getByRole("checkbox", { name: "lookup", exact: true })).not.toBeChecked();
  await dialog.getByRole("checkbox", { name: "Allow the full fixed offer" }).check();
  await dialog.getByRole("button", { name: "Save team limit" }).click();
  expect(
    ((await fresh.call("mcp.team_tool_policies", {}, team.shared_id)) as typeof policies)[0]?.selected,
  ).toBeNull();
  const hindi = await browser.newContext();
  try {
    const translated = await hindi.newPage();
    await translated.addInitScript(() =>
      localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi" })),
    );
    await fresh.open(translated, "/connections", team.shared_id);
    await expect(translated.getByRole("region", { name: "टीम के टूल की सीमाएँ" })).toBeVisible();
  } finally {
    await hindi.close();
  }
  await fresh.open(page, "/connections", local);
  await expect(page.getByRole("region", { name: "Team tool limits" })).toHaveCount(0);
});
