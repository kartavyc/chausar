import type { Conversation, Run } from "../../src/contracts";
import { expect, test } from "./fixtures";

const versions = [
  {
    language: "en",
    activity: "Tool activity",
    calls: (n: number) => `${n} tool calls`,
    earlier: ["1 earlier step", "2 earlier steps"],
    milliseconds: "ms",
    seconds: "s",
  },
  {
    language: "hi",
    activity: "टूल की गतिविधि",
    calls: (n: number) => `साधन का ${n} बार उपयोग`,
    earlier: ["1 पिछला कदम", "2 पिछले कदम"],
    milliseconds: "मिलीसेकंड",
    seconds: "से.",
  },
];

for (const copy of versions) {
  test(`limits live tool progress and remembers the settled trace in ${copy.language}`, async ({
    app,
    page,
  }) => {
    const workspace = await app.workspace("Paper workshop");
    const chat = (await app.call(
      "conversations.create",
      { title: "Paper notes" },
      workspace,
    )) as Conversation;
    const path = "paper.txt";
    const privateResult = "FIXTURE_PRIVATE_TOOL_RESULT";
    await app.call("files.write", { path, text: privateResult }, workspace);
    await page.addInitScript(
      (language) => localStorage.setItem("chausar.prefs", JSON.stringify({ language, showToolNames: true })),
      copy.language,
    );
    await page.setViewportSize({ width: copy.language === "hi" ? 390 : 1200, height: 900 });
    await app.open(page, "/chat/" + chat.id, workspace);

    const when = "Check the paper workspace a few times";
    const answer = "I finished checking the paper workspace.";
    const twoReads = () => ({ tool: { name: "files.read", input: { path } } });
    const list = () => ({ tool: { name: "files.list", input: {} } });
    const eighth = Promise.withResolvers<void>();
    const finishing = Promise.withResolvers<void>();
    app.ai.turns.push({
      when,
      steps: [
        twoReads,
        twoReads,
        ...Array.from({ length: 5 }, () => list),
        async () => {
          await eighth.promise;
          return list();
        },
        async () => {
          await finishing.promise;
          return { text: answer };
        },
      ],
    });

    const progress = page.getByRole("list", { name: copy.activity });
    const rows = progress.getByRole("listitem").locator("code");
    const trigger = (n: number) => page.getByRole("button", { name: copy.calls(n) });
    try {
      const sent = (await app.call("messages.send", { conversation_id: chat.id, text: when }, workspace)) as {
        run_id: string;
      };
      await expect(trigger(7)).toHaveAttribute("aria-expanded", "true");
      await expect(trigger(7)).toHaveAttribute("aria-controls", /.+/);
      await expect(page.getByText(copy.earlier[0]!, { exact: true })).toBeVisible();
      await expect(rows).toHaveText(["files.read", ...Array.from({ length: 5 }, () => "files.list")]);

      await trigger(7).press("Space");
      eighth.resolve();
      await expect(trigger(8)).toHaveAttribute("aria-expanded", "false");
      await expect(progress).toHaveCount(0);
      await expect(trigger(8)).toBeFocused();
      await trigger(8).press("Enter");
      await expect(page.getByText(copy.earlier[1]!, { exact: true })).toBeVisible();
      await expect(rows).toHaveText(Array.from({ length: 6 }, () => "files.list"));

      finishing.resolve();
      await expect(page.getByText(answer, { exact: true })).toBeVisible();
      await expect(trigger(8)).toHaveAttribute("aria-expanded", "false");
      await expect(progress).toHaveCount(0);
      let run: Run | undefined;
      await expect
        .poll(async () => {
          run = (await app.call("runs.get", { id: sent.run_id }, workspace)) as Run;
          return run.state;
        })
        .toBe("done");
      expect(run?.started_at).toEqual(expect.any(Number));
      expect(run?.ended_at).toEqual(expect.any(Number));
      const elapsed = run!.ended_at! - run!.started_at!;
      const settledDuration =
        elapsed < 1000 ? `${elapsed} ${copy.milliseconds}` : `${Math.round(elapsed / 1000)} ${copy.seconds}`;
      await expect(trigger(8)).toContainText(settledDuration);

      await trigger(8).press("Space");
      await expect(rows).toHaveText([
        "files.read",
        "files.read",
        ...Array.from({ length: 6 }, () => "files.list"),
      ]);
      await expect(page.getByText(copy.earlier[1]!, { exact: true })).toHaveCount(0);
      await expect(page.locator("body")).not.toContainText(privateResult);
      await page.reload();
      await expect(trigger(8)).toHaveAttribute("aria-expanded", "false");
      await expect(trigger(8)).toContainText(settledDuration);
    } finally {
      eighth.resolve();
      finishing.resolve();
    }
  });
}
