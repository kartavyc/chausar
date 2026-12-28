import type { Agent, Message, MessageAnswer, MessageAsk, Part, Run, Task } from "../../src/contracts";
import { expect, KEYS, test } from "./fixtures";

const words = {
  en: {
    navigation: "Open questions",
    input: "Your answer",
    answer: "Answer",
    first: "What should the box label say?",
    second: "Which marks should we print?",
    option: "This side up",
    firstAnswer: "Sample stock",
    secondAnswer: "Add a small border",
  },
  hi: {
    navigation: "जिन सवालों के जवाब बाकी हैं",
    input: "आपका जवाब",
    answer: "जवाब दें",
    first: "डिब्बे के लेबल पर क्या लिखें?",
    second: "कौन से निशान छापें?",
    option: "इस तरफ़ ऊपर",
    firstAnswer: "नमूने का सामान",
    secondAnswer: "पतली किनारी भी जोड़ें",
  },
};

for (const language of ["en", "hi"] as const) {
  test(`answers two of the same agent's questions independently while its task is working (${language})`, async ({
    fresh: app,
    page,
  }) => {
    const copy = words[language];
    await page.setViewportSize({ width: 1150, height: 720 });
    await page.addInitScript((lang) => {
      localStorage.setItem("chausar.prefs", JSON.stringify({ language: lang }));
    }, language);
    await page.route("**/*", (route) =>
      new URL(route.request().url()).origin === app.url ? route.continue() : route.abort(),
    );
    await app.call("providers.connect", { id: "openai", key: KEYS.good });
    const ws = await app.workspace("Packing studio");
    const agent = (await app.call(
      "agents.create",
      { name: "Asha", provider_id: "openai", wait_for_ai: true, plan_first: false, skills: ["@none"] },
      ws,
    )) as Agent;

    const finish = Promise.withResolvers<void>();
    const title = "Prepare a sample box label";
    const ask = (input: MessageAsk) => () => ({ tool: { name: "messages.ask", input } });
    app.ai.turns = [
      {
        when: title,
        steps: [
          ask({ question: copy.first, person_only: true }),
          ask({ question: copy.second, options: [copy.option], multiple: true, person_only: true }),
          async (_out, disconnected) => {
            await Promise.race([
              finish.promise,
              new Promise<void>((resolve) =>
                disconnected.addEventListener("abort", () => resolve(), { once: true }),
              ),
            ]);
            return { text: "Sample label prepared." };
          },
        ],
      },
    ];

    try {
      const task = (await app.call("tasks.create", { title, agent_id: agent.id }, ws)) as Task;
      const chat = task.conversation_id!;
      const run = () => app.call("runs.get", { id: task.run_id! }, ws) as Promise<Run>;
      const questions = async () => {
        const messages = (await app.call("messages.list", { conversation_id: chat }, ws)) as Message[];
        return messages
          .filter(
            (message) =>
              message.run_id === task.run_id &&
              message.sender.kind === "agent" &&
              message.sender.agent_id === agent.id,
          )
          .flatMap((message) => message.parts)
          .filter((part): part is Extract<Part, { type: "question" }> => part.type === "question");
      };
      await expect
        .poll(async () => (await questions()).map(({ text }) => text).sort())
        .toEqual([copy.first, copy.second].sort());
      const initial = await questions();
      const firstId = initial.find(({ text }) => text === copy.first)!.id;
      const secondId = initial.find(({ text }) => text === copy.second)!.id;
      const answers = async () =>
        Object.fromEntries((await questions()).map(({ id, answer }) => [id, answer ?? null]));
      expect(await answers()).toEqual({ [firstId]: null, [secondId]: null });
      expect((await run()).state).toBe("working");

      // Delay only the first answer frame so the second really reaches the engine first.
      const sent: MessageAnswer[] = [];
      let sendFirst: (() => void) | undefined;
      await page.routeWebSocket("**/rpc", (socket) => {
        const server = socket.connectToServer();
        socket.onMessage((message) => {
          const frame = JSON.parse(String(message)) as { op?: string; input?: MessageAnswer };
          if (frame.op === "messages.answer" && frame.input) {
            sent.push(frame.input);
            if (frame.input.id === firstId) {
              sendFirst = () => server.send(message);
              return;
            }
          }
          server.send(message);
        });
        server.onMessage((message) => socket.send(message));
      });
      await app.open(page, "/chat/" + chat, ws);
      const nav = page.getByRole("navigation", { name: copy.navigation });
      const first = page.getByRole("region", { name: copy.first, exact: true });
      const second = page.getByRole("region", { name: copy.second, exact: true });
      const firstInput = first.getByRole("textbox", { name: copy.input });
      const secondInput = second.getByRole("textbox", { name: copy.input });
      const firstSubmit = first.getByRole("button", { name: copy.answer, exact: true });
      const secondSubmit = second.getByRole("button", { name: copy.answer, exact: true });

      await nav.getByRole("button", { name: copy.first, exact: true }).click();
      await expect(first).toBeFocused();
      await firstInput.fill(copy.firstAnswer);
      await nav.getByRole("button", { name: copy.second, exact: true }).click();
      await expect(second).toBeFocused();
      await expect(secondInput).toHaveValue("");
      await second.getByRole("checkbox", { name: copy.option }).check();
      await secondInput.fill(copy.secondAnswer);
      await nav.getByRole("button", { name: copy.first, exact: true }).click();
      await expect(first).toBeFocused();
      await expect(firstInput).toHaveValue(copy.firstAnswer);
      await firstSubmit.click();
      await expect(firstSubmit).toBeDisabled();
      await expect.poll(() => sendFirst !== undefined).toBe(true);
      await expect(secondSubmit).toBeEnabled();
      await expect(secondInput).toHaveValue(copy.secondAnswer);
      await expect(second.getByRole("checkbox", { name: copy.option })).toBeChecked();
      await secondSubmit.click();

      const secondAnswer = `${copy.option}, ${copy.secondAnswer}`;
      await expect.poll(answers).toEqual({ [firstId]: null, [secondId]: secondAnswer });
      await expect(second).toContainText(secondAnswer);
      await expect(nav.getByRole("button", { name: copy.second, exact: true })).toHaveCount(0);
      await expect(firstInput).toHaveValue(copy.firstAnswer);
      await expect(firstSubmit).toBeDisabled();
      sendFirst!();
      await expect.poll(answers).toEqual({ [firstId]: copy.firstAnswer, [secondId]: secondAnswer });
      expect(sent).toEqual([
        { id: firstId, answer: copy.firstAnswer },
        { id: secondId, answer: secondAnswer },
      ]);
      expect((await run()).state).toBe("working");

      await page.reload();
      await expect(first).toContainText(copy.firstAnswer);
      await expect(second).toContainText(secondAnswer);
      await expect(nav).toHaveCount(0);
    } finally {
      finish.resolve();
    }
  });
}
