import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { Dashboard, ViewResult } from "../../src/contracts";
import type { LauncherChoices } from "../../src/features/dashboards/desktop-upgrade";
import { expect, test } from "./fixtures";

test("review an installed page by keyboard and refuse a stale choice at a narrow width", async ({
  fresh: app,
  page,
}) => {
  const workspace = await app.workspace("Workshop");
  const save = async (title: string, prior?: Dashboard) =>
    (await app.call(
      "dashboards.save",
      {
        id: prior?.id,
        version: prior?.version,
        title: "Pickup",
        pages: [
          {
            id: "orders",
            title,
            widgets: [{ kind: "text", title: "Hours", options: { text: "Morning" } }],
          },
        ],
      },
      workspace,
    )) as Dashboard;
  const first = await save("Orders");
  const original = { id: first.id, page: "orders", version: first.version };
  const view = (await app.call(
    "dashboards.desktop_page",
    { target: original, render: false },
    workspace,
  )) as ViewResult;
  const id = view.launcher!;
  const folder = join(app.home, "desktop-pages");
  mkdirSync(folder, { recursive: true });
  const install = (approved: string[]) =>
    writeFileSync(
      join(folder, id + ".json"),
      JSON.stringify({
        id,
        workspace,
        target: original,
        scope: view.scope,
        approved,
        title: "Orders",
        hindi: false,
      }),
    );
  install([]);
  const next = await save("Orders today", first);
  const target = { ...original, version: next.version };
  // Only the OS bridge is a stand-in. Inspect the actual grant and page in the throwaway engine.
  let submitted: LauncherChoices | undefined;
  await page.exposeFunction(
    "manageCopy",
    async (request: { kind: string; id: string; choices?: LauncherChoices }) => {
      if (request.kind === "supported") return true;
      if (request.kind === "list") return [{ id, workspace, current: false, title: "Orders" }];
      expect(request.id).toBe(id);
      const result = (await app.call(
        "dashboards.desktop_page",
        { target, render: false, review_launcher: id },
        workspace,
      )) as ViewResult & {
        upgrade: { from: number; keep_ask: boolean; keep_notify: boolean; seen: string };
        ask_available: boolean;
      };
      expect(result.html).toBeFalsy();
      const { upgrade } = result;
      if (request.kind === "review")
        return {
          title: result.title,
          from: upgrade.from,
          seen: upgrade.seen,
          ask: upgrade.keep_ask,
          notify: upgrade.keep_notify,
          available: result.ask_available,
        };
      if (request.kind !== "update" || request.choices?.seen !== upgrade.seen) throw Error("stale");
      submitted = request.choices;
      return null;
    },
  );
  await page.addInitScript(
    ({ url, token }) => {
      Object.assign(window, {
        __CHAUSAR__: { url, token, platform: "desktop" },
        __TAURI__: {
          core: {
            invoke: async (name: string, args: { request: unknown }) => {
              if (name === "desktop_page_manage")
                return (window as unknown as { manageCopy: (input: unknown) => Promise<unknown> }).manageCopy(
                  args.request,
                );
              throw Error("unsupported");
            },
          },
        },
      });
    },
    { url: app.url, token: app.token },
  );
  await app.open(page, "/dashboards/" + first.id + "?page=orders", workspace);
  await page.getByRole("button", { name: "Look around first" }).click();
  await page.getByRole("button", { name: "Desktop page launchers" }).click();
  const review = page.getByRole("button", { name: "Review update" });
  await review.press("Enter");
  await page.setViewportSize({ width: 360, height: 640 });
  const dialog = page.getByRole("dialog", { name: "Review launcher access" });
  await expect(dialog).toContainText("From version 1 to version 2");
  const update = dialog.getByRole("button", { name: "Update launcher" });
  await dialog.getByRole("radio", { name: "Block questions" }).press("Space");
  await expect(update).toBeDisabled();
  await dialog.getByRole("radio", { name: "Allow notifications" }).press("Space");
  expect(await dialog.evaluate((node) => node.scrollWidth <= node.clientWidth)).toBe(true);
  install(["ask"]);
  await update.press("Enter");
  await expect(page.getByRole("alert").filter({ hasText: "review the launcher again" })).toBeVisible();
  expect(submitted).toBeUndefined();
  await review.press("Enter");
  await expect(dialog.getByRole("radio", { name: "Allow questions" })).toBeChecked();
  await expect(update).toBeDisabled();
  await dialog.getByRole("radio", { name: "Block notifications" }).press("Space");
  await update.press("Enter");
  await expect(page.getByText("Launcher updated. Reopen it to use your choices.")).toBeVisible();
  expect(submitted).toMatchObject({ ask: true, notify: false });
});
