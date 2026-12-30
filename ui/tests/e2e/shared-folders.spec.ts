import type { Agent, SharedFolderReview } from "@/contracts";
import { expect, test } from "./fixtures";

test("review one shared folder for two agents, add a file and revoke while viewing", async ({
  page,
  app,
}) => {
  const ws = await app.workspace("Meera Tea");
  const create = (name: string) => app.call("agents.create", { name }, ws) as Promise<Agent>;
  const first = await create("Riya");
  const second = await create("Kabir");
  const other = await create("Tara");
  const review = () => app.call("files.shared_folders", {}, ws) as Promise<SharedFolderReview>;
  const button = (name: string) => page.getByRole("button", { name, exact: true });
  const modal = page.getByRole("dialog", { name: "Shared folders" });
  const access = (name: string, level: string) =>
    modal.getByRole("radiogroup", { name, exact: true }).getByRole("radio", { name: level, exact: true });
  await app.open(page, "/files", ws);
  await button("Shared folders").click();
  await button("New shared folder").click();
  await modal.getByRole("textbox", { name: "Folder name" }).fill("चाय");
  await access(first.name, "Read and edit").click();
  await access(second.name, "Read only").click();
  await expect(access(other.name, "No access")).toBeChecked();
  await button("Review access").click();
  await expect(modal).toContainText("Read and edit");
  await expect(modal).toContainText("Read only");
  expect((await review()).folders).toEqual([]);
  await button("Create shared folder").click();
  await expect(button("Add a file")).toBeVisible();
  expect((await review()).folders[0]?.grants).toEqual({ [first.id]: "write", [second.id]: "read" });
  const [picker] = await Promise.all([page.waitForEvent("filechooser"), button("Add a file").click()]);
  await picker.setFiles({
    name: "orders.txt",
    mimeType: "text/plain",
    buffer: Buffer.from("Darjeeling breakfast tea"),
  });
  await button("orders.txt").click();
  await expect(modal).toContainText("Darjeeling breakfast tea");
  await page.keyboard.press("Escape");
  await page.goto(app.url + "/agents/" + first.id + "?tab=files");
  await button("चाय").click();
  await button("orders.txt").click();
  await expect(page.getByText("Darjeeling breakfast tea")).toBeVisible();
  await button("Shared folders").click();
  await button("Change access").click();
  await access(first.name, "No access").click();
  await access(second.name, "Read and edit").click();
  await button("Review access").click();
  await expect(modal).toContainText("Read and edit → No access");
  await button("Save access").click();
  await expect(button("Change access")).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(page.getByText(/shared folder is no longer available/)).toBeVisible();
  await expect(page.getByText("Darjeeling breakfast tea")).toHaveCount(0);
  await expect(button("चाय")).toHaveCount(0);
  expect((await review()).folders[0]?.grants).toEqual({ [second.id]: "write" });
  await page.goto(app.url + "/agents/" + other.id + "?tab=files");
  await expect(button("Own folder")).toBeVisible();
  await expect(button("चाय")).toHaveCount(0);
  await page.goto(app.url + "/agents/" + second.id + "?tab=files");
  await button("चाय").click();
  await button("orders.txt").click();
  await expect(page.getByText("Darjeeling breakfast tea")).toBeVisible();
});

test("Hindi review can keep a folder for the owner alone without changing other grants", async ({
  page,
  app,
}) => {
  const ws = await app.workspace("मसाला घर");
  const a = (await app.call("agents.create", { name: "नेहा" }, ws)) as Agent;
  const initial = (await app.call("files.shared_folders", {}, ws)) as SharedFolderReview;
  await app.call(
    "files.set_shared_folder",
    { name: "भाव", workspace_id: ws, create: true, revision: initial.revision, grants: { [a.id]: "read" } },
    ws,
  );
  await page.addInitScript(() => localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi" })));
  await app.open(page, "/files", ws);
  const button = (name: string) => page.getByRole("button", { name, exact: true });
  await button("साझा फ़ोल्डर").click();
  await button("भाव").click();
  await button("अनुमति बदलें").click();
  await button("सभी एजेंटों की अनुमति हटाएँ").click();
  await button("पहुँच की समीक्षा करें").click();
  await expect(page.getByText("सिर्फ़ आप", { exact: true })).toBeVisible();
  await button("अनुमति सहेजें").click();
  await expect(button("अनुमति बदलें")).toBeVisible();
  const saved = (await app.call("files.shared_folders", {}, ws)) as SharedFolderReview;
  expect(saved.folders).toEqual([{ name: "भाव", path: "Shared:/भाव", grants: {} }]);
});
