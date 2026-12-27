import type { File, Message, MessageSend, Pairing } from "../../src/contracts";
import { test, expect, type Stage } from "./fixtures";
import { caller } from "./seed";

async function teammate(app: Stage, ws: string) {
  const { code } = (await app.call("devices.pair_start", {
    name: "Team member",
    role: "member",
    workspaces: [ws],
  })) as Pairing;
  const result = await fetch(app.url + "/api/pair", {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ code }),
  });
  expect(result.ok).toBe(true);
  const { ok } = (await result.json()) as { ok: { token: string; device_id: string } };
  return { call: caller(app.url, ok.token), device: ok.device_id };
}
type Input = MessageSend & { conversation_id: string; text: string; files: string[] };

for (const scenario of [
  "another member",
  "other words",
  "edited text",
  "different files",
  "reordered files",
  "newer version of the same files",
  "two identical posts",
  "matching files",
  "only matching files",
] as const) {
  test("lost first receipt with " + scenario, async ({ app, page }) => {
    const ws = await app.workspace("Local receipts " + scenario);
    const member = scenario === "another member" ? await teammate(app, ws) : null;
    const words = scenario === "only matching files" ? "" : "Please check the afternoon count";
    const attachments = scenario.endsWith("files");
    let sends = 0;
    let chat = "";
    let problem = "";
    await page.routeWebSocket(/.*/, (socket) => {
      const server = socket.connectToServer();
      socket.onMessage(async (raw) => {
        const frame = JSON.parse(String(raw)) as { id: number; op?: string; input: Input };
        if (frame.op !== "messages.send") {
          server.send(raw);
          return;
        }
        sends++;
        chat = frame.input.conversation_id;
        // The browser loses its attempted send. Only this competing message
        // gets to the real engine, under the actual member or owner identity.
        try {
          const input = { ...frame.input };
          if (scenario === "other words" || scenario === "edited text") input.text = "A different request";
          if (scenario === "different files") {
            input.files = input.files.slice(1);
            input.expect_files = input.expect_files?.slice(1);
          }
          if (scenario === "reordered files") {
            input.files = [...input.files].reverse();
            input.expect_files = input.expect_files?.slice().reverse();
          }
          if (scenario === "newer version of the same files") {
            const current = (await app.call("files.get", { id: input.files[0] }, ws)) as File;
            const { id, version, sha256 } = (await app.call(
              "files.write",
              { path: current.path, text: "Newer bytes", expect_version: current.version },
              ws,
            )) as File;
            input.expect_files = [{ id, version, sha256 }, ...input.expect_files!.slice(1)];
          }
          const result = (await (member?.call ?? app.call)("messages.send", input, ws)) as {
            message_id: string;
          };
          if (scenario === "two identical posts") {
            // Both posts must have reached the transcript before the attempted send is checked.
            await app.call("messages.send", input, ws);
            await expect
              .poll(async () => {
                const rows = (await app.call("messages.list", { conversation_id: chat }, ws)) as Message[];
                return rows.filter((m) => m.sender.kind === "owner").length;
              })
              .toBe(2);
          }
          if (scenario === "edited text")
            await app.call("messages.edit", { id: result.message_id, text: words }, ws);
        } catch (err) {
          problem = String(err);
        }
        socket.send(
          JSON.stringify({ id: frame.id, error: { code: "uncertain", message: "Test connection dropped" } }),
        );
      });
      server.onMessage((raw) => socket.send(raw));
    });
    await app.open(page, "/chat/new", ws);
    if (attachments) {
      const chooser = page.waitForEvent("filechooser");
      await page.getByRole("button", { name: "Attach files", exact: true }).click();
      await (
        await chooser
      ).setFiles(
        ["One", "Two"].map((name) => ({
          name: name + ".txt",
          mimeType: "text/plain",
          buffer: Buffer.from(name),
        })),
      );
    }
    await page
      .getByRole("textbox", { name: /Message/ })
      .last()
      .fill(words);
    const send = page.getByRole("button", { name: "Send", exact: true });
    await expect(send).not.toHaveAttribute("aria-disabled", "true");
    await send.click();
    if (scenario === "matching files" || scenario === "only matching files") {
      const sent = page.getByRole("article", { name: "You said" });
      await expect(sent).toBeVisible();
      if (words) await expect(sent).toContainText(words);
    } else {
      await expect(
        page.getByText("Delivery was not confirmed. Check the conversation before sending again."),
      ).toBeVisible();
      await expect(page).toHaveURL(/\/chat\/new$/);
      await page.getByRole("button", { name: "Saved drafts (1)" }).click();
      const saved = page.getByRole("dialog");
      await expect(saved.getByText(words)).toBeVisible();
      if (attachments) await expect(saved).toContainText("One.txt, Two.txt");
    }
    expect(problem).toBe("");
    expect(sends).toBe(1);
    const rows = (await app.call("messages.list", { conversation_id: chat }, ws)) as Message[];
    const humans = rows.filter((m) => m.sender.kind === "owner" || m.sender.kind === "person");
    expect(humans).toHaveLength(scenario === "two identical posts" ? 2 : 1);
    if (member) expect(humans[0]?.sender).toEqual({ kind: "person", device_id: member.device });
    if (scenario === "edited text") expect(humans[0]?.edited_at).toBeTruthy();
    if (attachments)
      expect(humans[0]?.parts.filter((p) => p.type === "file").map((p) => p.name)).toEqual(
        scenario === "different files"
          ? ["Two.txt"]
          : scenario === "reordered files"
            ? ["Two.txt", "One.txt"]
            : ["One.txt", "Two.txt"],
      );
  });
}
