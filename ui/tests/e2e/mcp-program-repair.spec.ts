import { execFile } from "node:child_process";
import { createHash } from "node:crypto";
import { appendFile, mkdir, mkdtemp, readFile, realpath, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { dirname, join, normalize } from "node:path";
import { fileURLToPath } from "node:url";
import { promisify } from "node:util";
import { expect, test } from "@playwright/test";
import type { McpServer, Workspace } from "../../src/contracts";
import { startEngine } from "./engine";

const ui = process.env.CHAUSAR_UI ?? fileURLToPath(new URL("../../dist", import.meta.url));
const fixture = fileURLToPath(
  new URL("../../../crates/connect/tests/fixtures/standalone_mcp.rs", import.meta.url),
);

test("the desktop owner reviews and replaces a failed MCP program with its tools blocked", async ({
  page,
}) => {
  const bare = await mkdtemp(join(tmpdir(), "chausar-repair-"));
  const app = await startEngine(0, { ui, env: { HOME: bare, PATH: "/usr/bin:/bin" } }).catch(
    async (error) => {
      await rm(bare, { recursive: true, force: true });
      throw error;
    },
  );
  try {
    const home = await realpath(app.home);
    const suffix = process.platform === "win32" ? ".exe" : "";
    const source = join(home, "synthetic-mcp-fixture" + suffix);
    await promisify(execFile)("rustc", ["--edition=2024", fixture, "-o", source], {
      env: { ...process.env, RUSTUP_AUTO_INSTALL: "0" },
    });
    const original = await readFile(source);
    const digest = createHash("sha256").update(original).digest("hex");

    const { id: workspace } = (await app.call("workspaces.create", {
      name: "Program repair workshop",
      kind: "business",
    })) as Workspace;
    const cwd = join(home, "old-working-folder");
    await mkdir(cwd);
    const transport = {
      kind: "stdio",
      command: join(cwd, "missing-mcp-program" + suffix),
      args: ["--old-argument"],
      cwd,
    };
    const { id } = (await app.call("mcp.add", { name: "Repair fixture", transport }, workspace)) as McpServer;
    const current = async () =>
      ((await app.call("mcp.list", {}, workspace)) as McpServer[]).find((row) => row.id === id)!;

    await page.addInitScript(
      ({ url, token, workspace }) => {
        Object.assign(window, { __CHAUSAR__: { url, token, platform: "desktop" } });
        sessionStorage.setItem("chausar.window-workspace." + new URL(url).host, workspace);
      },
      { url: app.url, token: app.token, workspace },
    );
    await page.goto(`${app.url}/connections?panel=mcp:${id}`);
    const panel = page.getByRole("complementary", { name: "Details" });
    const button = (name: string) => panel.getByRole("button", { name, exact: true });
    await button("Check").click();
    await expect(
      panel.getByText("The tool server program could not be found.", { exact: true }),
    ).toBeVisible();
    await button("Replace local program").click();

    const review = button("Review program");
    const install = button("Install and retry check");
    const displayedDigest = panel.getByText(`SHA-256 ${digest}`, { exact: true });
    await panel.getByLabel("Full path to the replacement program").fill(source);
    await expect(install).toHaveCount(0);
    await review.click();
    await expect(panel.getByText(source, { exact: true })).toBeVisible();
    await expect(displayedDigest).toBeVisible();

    // A change to the reviewed file must reject installation and leave the old launch in place.
    await appendFile(source, "changed after review");
    await install.click();
    await expect(
      panel
        .getByRole("alert")
        .filter({ hasText: "Review the tool server and its replacement program again." }),
    ).toBeVisible();
    expect(await current()).toMatchObject({ state: "failed", transport });
    await expect(install).toHaveCount(0);

    await writeFile(source, original);
    await review.click();
    await expect(displayedDigest).toBeVisible();
    await install.click();

    const selection = panel.getByRole("region", { name: "Tools this workspace may use" });
    await expect(selection.getByText("0 chosen, 1 blocked")).toBeVisible();
    await expect(button("Replace local program")).toHaveCount(0);
    await selection.getByRole("button", { name: "Choose tools" }).click();
    const lookup = selection.getByRole("checkbox", { name: "lookup", exact: true });
    await expect(lookup).toBeVisible();
    await expect(lookup).not.toBeChecked();

    const installed = await current();
    expect(installed.state).toBe("ready");
    if (installed.transport.kind !== "stdio") throw new Error("Expected a local MCP replacement");
    expect(installed.transport.args).toEqual([]);
    expect(installed.transport.cwd).toBeUndefined();
    expect(dirname(normalize(installed.transport.command))).toBe(join(home, "programs"));
    expect(await readFile(installed.transport.command)).toEqual(original);
    expect(installed.tools).toEqual([]);
    expect(installed.withheld?.map((tool) => tool.name)).toEqual(["lookup"]);
    await expect(app.call(installed.withheld![0]!.tool, {}, workspace)).rejects.toThrow(
      "The owner has not chosen lookup from Repair fixture for this workspace.",
    );
  } finally {
    await app.kill();
    app.stop();
    await rm(bare, { recursive: true, force: true });
  }
});
