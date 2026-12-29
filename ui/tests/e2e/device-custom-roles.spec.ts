import type { Locator } from "@playwright/test";
import type { Agent, Me, Pairing } from "../../src/contracts";
import { desktopComputers } from "./computers";
import { expect, test } from "./fixtures";
import { caller } from "./seed";

const messages = {
  en: {
    create: "Create custom role",
    name: "Role name",
    none: "No access",
    view: "Read chats",
    manage: "Manage agent",
    review: "Review role",
    save: "Save custom role",
    change: "Change custom role for Sample tablet",
    remove: "Remove custom role",
    reviewRemoval: "Review removal of Studio lead",
    remaining: "Remaining roles",
    reviewChange: "Review role change",
    apply: "Apply custom roles",
    edit: "Edit role Studio review",
    revoke: "Revoke custom role",
    revoked: "Role revoked",
    closed: "Agent access in this workspace will be closed.",
  },
  hi: {
    create: "कस्टम भूमिका बनाएँ",
    name: "भूमिका का नाम",
    none: "कोई ऐक्सेस नहीं",
    view: "चैट पढ़ें",
    manage: "एजेंट संभालें",
    review: "भूमिका की समीक्षा करें",
    save: "कस्टम भूमिका सहेजें",
    change: "Sample tablet की कस्टम भूमिका बदलें",
    remove: "कस्टम भूमिका हटाएँ",
    reviewRemoval: "Studio lead हटाने की समीक्षा करें",
    remaining: "बाकी भूमिकाएँ",
    reviewChange: "भूमिका में बदलाव की समीक्षा करें",
    apply: "कस्टम भूमिकाएँ लागू करें",
    edit: "Studio review भूमिका बदलें",
    revoke: "कस्टम भूमिका वापस लें",
    revoked: "भूमिका वापस ली गई",
    closed: "इस कार्यक्षेत्र में एजेंट की पहुँच बंद हो जाएगी।",
  },
};

for (const language of ["en", "hi"] as const) {
  test(
    "desktop custom role review and connected member access (" + language + ")",
    async ({ fresh, page, browser }) => {
      const words = messages[language];
      const room = await fresh.workspace("Sample studio");
      const other = await fresh.workspace("Other studio");
      const agent = (name: string, ws = room) => fresh.call("agents.create", { name }, ws) as Promise<Agent>;
      const reader = await agent("Proof assistant");
      const reviewer = await agent("Review assistant");
      const hidden = await agent("Other workspace assistant", other);
      const invitation = (await fresh.call("devices.pair_start", {
        name: "Sample tablet",
        role: "member",
        workspaces: [room],
      })) as Pairing;
      const response = await fetch(fresh.url + "/api/pair", {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify({ code: invitation.code, name: "Sample tablet" }),
      });
      expect(response.ok).toBe(true);
      const { ok } = (await response.json()) as { ok: { token: string; device_id: string } };
      const call = caller(fresh.url, ok.token);
      await fresh.call("devices.set_agents", {
        id: ok.device_id,
        workspace_id: room,
        agents: { [reader.id]: "view", [reviewer.id]: "manage" },
      });
      const [host, url, token] = [new URL(fresh.url).host, fresh.url, ok.token];
      const member = await browser.newPage();
      try {
        await member.addInitScript(
          ({ host, url, token, room }) => {
            sessionStorage.setItem("chausar.window-workspace." + host, room);
            localStorage.setItem(
              "chausar.servers",
              JSON.stringify({ servers: [{ id: host, name: "Sample studio", url, token }], current: host }),
            );
          },
          { host, url, token, room },
        );
        await member.goto(fresh.url + "/agents");
        const memberAgent = (name: string) => member.getByRole("link", { name, exact: true });
        await expect(memberAgent(reader.name)).toBeVisible();
        await expect(memberAgent(reviewer.name)).toBeVisible();

        await desktopComputers(page, fresh, room, []);
        await page.addInitScript(
          ({ language, room }) =>
            localStorage.setItem("chausar.prefs", JSON.stringify({ language, lookedAround: [room] })),
          { language, room },
        );
        await page.goto("http://tauri.localhost/settings/devices");
        const dialog = page.getByRole("dialog");
        const click = (name: string, parent: Locator | typeof page = page) =>
          parent.getByRole("button", { name, exact: true }).click();
        const level = (name: string) => dialog.getByRole("combobox", { name, exact: true });
        const choose = async (field: Locator, value: string) => {
          await field.click();
          await page.getByRole("option", { name: value, exact: true }).click();
        };
        const check = async (expected: NonNullable<Me["agents"]>) => {
          const me = (await call("people.me", {}, room)) as Me;
          expect(me.role).toBe("member");
          expect(me.agents).toEqual(expected);
        };

        await click(words.create);
        await expect(level(reader.name)).toContainText(words.none);
        await expect(level(hidden.name)).toHaveCount(0);
        await dialog.getByRole("textbox", { name: words.name }).fill("Studio review");
        await choose(level(reader.name), words.manage);
        await choose(level(reviewer.name), words.view);
        await click(words.review, dialog);
        await expect(dialog).toContainText(reader.name + " · " + words.manage);
        await check({ [reader.id]: "view", [reviewer.id]: "manage" });
        await click(words.save, dialog);
        await expect(dialog).toHaveCount(0);

        await click(words.change);
        const role = (name: string) => dialog.getByRole("checkbox", { name, exact: true });
        await role("Studio review").press("Space");
        await expect(role("Studio review")).toBeChecked();
        await click(words.reviewChange, dialog);
        await expect(dialog).toContainText(reader.name + " · " + words.view);
        await expect(dialog).toContainText(reviewer.name + " · " + words.view);
        await click(words.apply, dialog);
        await expect(dialog).toHaveCount(0);
        await check({ [reader.id]: "view", [reviewer.id]: "view" });

        // Combine a stronger grant with the first role. Device limits still apply.
        await click(words.create);
        await dialog.getByRole("textbox", { name: words.name }).fill("Studio lead");
        await choose(level(reviewer.name), words.manage);
        await click(words.review, dialog);
        await click(words.save, dialog);
        await expect(dialog).toHaveCount(0);
        await click(words.change);
        await expect(role("Studio review")).toBeChecked();
        await role("Studio lead").check();
        await click(words.reviewChange, dialog);
        await expect(dialog).toContainText(reader.name + " · " + words.view);
        await expect(dialog).toContainText(reviewer.name + " · " + words.manage);
        await check({ [reader.id]: "view", [reviewer.id]: "view" });
        await click(words.apply, dialog);
        await expect(dialog).toHaveCount(0);
        await check({ [reader.id]: "view", [reviewer.id]: "manage" });

        // Confirm the exact device and surviving role before removing the stronger grant.
        await click(words.reviewRemoval);
        await expect(dialog).toContainText("Sample tablet");
        await expect(dialog).toContainText(words.remaining);
        await expect(dialog).toContainText("Studio review");
        await expect(dialog).toContainText(reviewer.name + " · " + words.view);
        await check({ [reader.id]: "view", [reviewer.id]: "manage" });
        await click(words.remove, dialog);
        await expect(dialog).toHaveCount(0);
        await expect(page.getByRole("button", { name: words.reviewRemoval })).toHaveCount(0);
        await check({ [reader.id]: "view", [reviewer.id]: "view" });

        await click(words.edit);
        // Verify the owner has received the new roster before checking the
        // member view. A missing link alone can pass before the update arrives.
        const newcomer = await agent("New studio helper");
        await expect(level(newcomer.name)).toContainText(words.none);
        await expect(memberAgent(newcomer.name)).toHaveCount(0);
        await choose(level(reviewer.name), words.none);
        await click(words.review, dialog);
        await expect(dialog).toContainText("Sample tablet");
        await click(words.save, dialog);
        await expect(dialog).toHaveCount(0);
        await expect(memberAgent(reviewer.name)).toHaveCount(0);
        await expect(memberAgent(reader.name)).toBeVisible();
        await check({ [reader.id]: "view" });
        await expect(memberAgent(newcomer.name)).toHaveCount(0);

        await click(words.change);
        await role("Studio review").uncheck();
        await click(words.reviewChange, dialog);
        await expect(dialog).toContainText(words.closed);
        await click(words.revoke, dialog);
        await expect(page.getByText(words.revoked, { exact: true })).toBeVisible();
        await expect(memberAgent(reader.name)).toHaveCount(0);
        await check({});
      } finally {
        await member.close();
      }
    },
  );
}
