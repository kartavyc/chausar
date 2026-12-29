import { contrast } from "../../src/kit/palette";
import { expect, test } from "./fixtures";

test("a workspace can distinguish replies without changing a picture, names or user messages", async ({
  page,
  app,
}, info) => {
  const ws = await app.workspace("Two assistants");
  const agent = (await app.call("agents.create", { name: "Mira", avatar: { color: "#109977" } }, ws)) as {
    id: string;
  };
  const other = (await app.call("agents.create", { name: "Dev", chat_color: "#2866dd" }, ws)) as {
    id: string;
  };
  const read = async () => (await app.call("agents.get", { id: agent.id }, ws)) as { chat_color?: string };
  const path = "/agents/" + agent.id + "?tab=details";
  await app.open(page, path, ws);
  const entry = page.getByRole("button", { name: /Reply colour/ });
  const popup = page.getByRole("dialog", { name: "Reply colour" });
  const code = popup.getByRole("textbox", { name: "Colour code" });
  const save = popup.getByRole("button", { name: "Save colour" });
  await entry.click();
  await popup.getByRole("button", { name: "Amber" }).click();
  await expect(code).toHaveValue("#cf7719");
  await popup.getByRole("button", { name: "Cancel" }).click();
  expect((await read()).chat_color).toBeFalsy();
  await entry.click();
  await code.fill("red");
  await expect(save).toBeDisabled();
  for (const scheme of ["light", "dark"] as const) {
    await page.emulateMedia({ colorScheme: scheme });
    await expect(page.locator("html")).toHaveAttribute("data-theme", scheme);
    for (const hue of ["#000000", "#ffffff", "#0000ff", "#ffff00", "#ff00ff"]) {
      await code.fill(hue);
      const colours = await popup.getByText(/I can turn these notes/).evaluate((el) => {
        const css = getComputedStyle(el);
        const ctx = document.createElement("canvas").getContext("2d")!;
        const hex = (v: string) => {
          ctx.fillStyle = v;
          ctx.fillRect(0, 0, 1, 1);
          return (
            "#" +
            Array.from(ctx.getImageData(0, 0, 1, 1).data.slice(0, 3))
              .map((c) => c.toString(16).padStart(2, "0"))
              .join("")
          );
        };
        return [
          css.backgroundColor,
          ...["--fg", "--mute", "--link"].map((name) => css.getPropertyValue(name)),
        ].map(hex);
      });
      for (const v of colours.slice(1)) expect(contrast(colours[0]!, v)).toBeGreaterThanOrEqual(4.5);
    }
  }
  await page.setViewportSize({ width: 390, height: 844 });
  await code.fill("#BD4279");
  await expect(save).toBeEnabled();
  await page.screenshot({ path: info.outputPath("colour.png"), animations: "disabled" });
  expect(await popup.evaluate((el) => el.scrollWidth - el.clientWidth)).toBeLessThanOrEqual(1);
  await save.click();
  await expect(entry).toContainText("#BD4279");
  expect(await read()).toMatchObject({ chat_color: "#bd4279", avatar: { color: "#109977" } });
  await page.setViewportSize({ width: 1280, height: 800 });
  const { id } = (await app.call(
    "conversations.create",
    { title: "Prep", kind: "group", agent_ids: [agent.id, other.id] },
    ws,
  )) as { id: string };
  await page.goto(app.url + "/chat/" + id);
  const checks = [
    ["Mira", "Check the draft budget", "The venue is within budget.", agent.id],
    ["Dev", "Check the invitations", "The guest list needs a final review.", other.id],
  ] as const;
  for (const [, text, reply, to] of checks) {
    app.ai.turns.push({ when: text, steps: [() => ({ text: reply })] });
    await app.call("messages.send", { conversation_id: id, to: [to], text }, ws);
    await expect(page.getByText(reply, { exact: true }).first()).toBeVisible();
  }
  await page.getByRole("button", { name: "Conversations", exact: true }).click();
  const entryInList = page.locator("li", { has: page.getByRole("link", { name: "Prep", exact: true }) });
  await expect(entryInList).toContainText("Dev: The guest list needs a final review.");
  await expect(entryInList).not.toContainText("Mira:");
  const tinted = page.locator("main [style*='border-inline-start-color']");
  await expect(tinted.filter({ hasText: "within budget" })).toHaveCount(1);
  await expect(tinted.filter({ hasText: "The guest list" })).toHaveCount(1);
  await expect(tinted.filter({ hasText: "Check the invitations" })).toHaveCount(0);
  expect(await tinted.first().evaluate((el) => getComputedStyle(el).backgroundColor)).not.toEqual(
    await tinted.last().evaluate((el) => getComputedStyle(el).backgroundColor),
  );
  await page.screenshot({ path: info.outputPath("chat.png"), animations: "disabled" });
  await page.goto(app.url + path);
  await expect(entry).toContainText("#BD4279");
  await entry.click();
  await popup.getByRole("button", { name: "Default" }).click();
  await app.call(
    "agents.update",
    { id: agent.id, expected_chat_color: "#bd4279", chat_color: "#112233" },
    ws,
  );
  await expect(save).toBeDisabled();
  await popup.getByRole("button", { name: "Cancel" }).click();
  await entry.click();
  await popup.getByRole("button", { name: "Default" }).click();
  await save.click();
  await expect(entry).toContainText("Default");
  expect((await read()).chat_color).toBeFalsy();
});
