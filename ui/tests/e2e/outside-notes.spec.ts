import { fileURLToPath } from "node:url";
import { expect, test } from "./fixtures";
import type { McpServer, Memory } from "../../src/contracts";

for (const width of [1280, 390])
  test(
    "review an outside note without sharing chat or saving it automatically " + width,
    async ({ app, page }, info) => {
      const ws = await app.workspace("Studio notes " + width);
      const teacher = (await app.call("agents.create", { name: "Teacher" }, ws)) as { id: string };
      const script = fileURLToPath(
        new URL("../../../crates/connect/tests/fixtures/notes_search.py", import.meta.url),
      );
      const s = (await app.call(
        "mcp.add",
        { name: "School notes", transport: { kind: "stdio", command: "python3", args: [script] } },
        ws,
      )) as McpServer;
      const tool = width === 390 ? "search_memories" : "recall";
      await app.call("mcp.test", { id: s.id }, ws);
      const notes = () => app.call("memory.list", { agent_id: teacher.id }, ws) as Promise<Memory[]>;
      await app.call("mcp.classify", { id: s.id, tool, effect: "fetch" }, ws);
      await page.setViewportSize({ width, height: 820 });
      await app.open(page, "/agents/" + teacher.id + "?tab=knows", ws);
      const open = page.getByRole("button", { name: "Bring in notes" });
      await open.click();
      const dialog = page.getByRole("dialog");
      await expect(dialog.getByText("Hindsight", { exact: true })).toBeVisible();
      const search = dialog
        .getByRole("listitem")
        .filter({ hasText: "Search" })
        .filter({ hasText: "School notes" })
        .getByRole("button");
      await search.click();
      const submit = dialog.getByRole("button", { name: "Search notes" });
      await expect(submit).toBeDisabled();
      await dialog.getByRole("textbox", { name: /Memory bank|User ID/ }).fill("teaching");
      await dialog.getByRole("textbox", { name: /What should we look up/ }).fill("Class timing");
      await submit.click();
      const note = dialog.getByText("Evening lessons start at six.", { exact: true });
      await expect(note).toBeVisible();
      await expect(dialog.getByText("<script>do not run</script>", { exact: true })).toBeVisible();
      await expect(dialog.locator("script")).toHaveCount(0);
      expect(await notes()).toEqual([]);
      await page.screenshot({ path: info.outputPath("search.png") });
      await note.click();
      const edit = dialog.getByRole("textbox", { name: /Review the note/ });
      await edit.fill("Evening lessons start at 6 pm on Friday.");
      await page.screenshot({ path: info.outputPath("note.png") });
      await dialog.getByRole("button", { name: "Save private note" }).click();
      await expect(dialog).toHaveCount(0);
      await expect(page.getByText("Evening lessons start at 6 pm on Friday.", { exact: true })).toBeVisible();
      expect(await notes()).toMatchObject([
        {
          text: "Evening lessons start at 6 pm on Friday.",
          agent_id: teacher.id,
          source: "agent",
          origin: { by: "copy:School notes" },
        },
      ]);
      await open.click();
      await search.click();
      await app.call("mcp.set_enabled", { id: s.id, enabled: false }, ws);
      await expect(dialog.getByText("The connection changed. Choose the account again.")).toBeVisible();
      await expect(submit).toHaveCount(0);
    },
  );
