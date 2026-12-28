import type { Conversation, Dashboard, Message, PageRoutineList, Routine } from "../../src/contracts";
import { expect, KEYS, test } from "./fixtures";

const request = "Make a page for the fictional bakery.";
const prompt = "Count the sample loaves for the fictional bakery.";
const title = "Count the loaves";

type Press = { dashboard_id: string; version: number; key: string };
type Frame = { id?: number; op?: string; input?: unknown; subscribe?: unknown; ok?: { id?: string } };

test("a page routine starts once, survives a lost answer and refuses a stale page", async ({
  fresh: app,
  page,
}) => {
  test.setTimeout(60_000);
  await app.call("providers.connect", { id: "openai", key: KEYS.good });
  // The only AI this engine can reach is the stand-in on this computer.
  const onlyStandIn = async () => {
    const providers = (await app.call("providers.list", {})) as {
      id: string;
      connected: boolean;
      base_url?: string | null;
    }[];
    expect(providers.filter((p) => p.connected)).toMatchObject([{ id: "openai", base_url: app.ai.url }]);
  };
  await onlyStandIn();
  const ws = await app.workspace("Sample bakery");
  const call = <T>(op: string, input: unknown = {}) => app.call(op, input, ws) as Promise<T>;
  const chat = await call<Conversation>("conversations.create", { title: "Bakery desk" });
  const agent = chat.agent_ids[0]!;

  let counted = 0;
  app.ai.turns.push(
    {
      when: request,
      steps: [
        () => ({
          tool: {
            name: "dashboards.save",
            input: {
              title: "Bakery week",
              pages: [
                {
                  title: "Plan",
                  widgets: [{ kind: "text", title: "Oven", options: { text: "Heat at six." } }],
                },
              ],
            },
          },
        }),
        () => ({ text: "The bakery page is saved." }),
      ],
    },
    {
      when: prompt,
      steps: [
        () => {
          counted++;
          return { text: "Twelve sample loaves." };
        },
      ],
    },
  );

  // Everything goes to the real engine. One answer can be lost on the way back and one press held.
  const presses: Press[] = [];
  let fault: "lose" | "hold" | undefined;
  let release: (() => void) | undefined;
  let thrownAway: Frame | undefined;
  let connections = 0;
  let listening = 0;
  let droppedOn = 0;
  await page.routeWebSocket("**/rpc", (socket) => {
    const server = socket.connectToServer();
    const connection = ++connections;
    let lose: number | undefined;
    socket.onMessage((message) => {
      const frame = JSON.parse(String(message)) as Frame;
      // The app subscribes once the engine has welcomed it.
      if (frame.subscribe) listening = connection;
      if (frame.op === "routines.run_from_page") {
        presses.push(frame.input as Press);
        const now = fault;
        fault = undefined;
        if (now === "lose") lose = frame.id;
        if (now === "hold") {
          release = () => server.send(message);
          return;
        }
      }
      server.send(message);
    });
    server.onMessage((message) => {
      const frame = JSON.parse(String(message)) as Frame;
      if (lose !== undefined && frame.id === lose) {
        thrownAway = frame;
        droppedOn = connection;
        void socket.close();
        void server.close();
        return;
      }
      socket.send(message);
    });
  });

  await app.open(page, "/chat/" + chat.id, ws);
  const box = page.getByRole("textbox", { name: /Message/ }).last();
  await box.fill(request);
  await box.press("Enter");
  await expect(page.getByRole("log")).toContainText("The bakery page is saved.", { timeout: 15_000 });
  const boards = await call<Dashboard[]>("dashboards.list");
  expect(boards).toMatchObject([{ version: 1, created_by: expect.stringMatching(/^agent:/) }]);
  const id = boards[0]!.id;
  const origins = await call<PageRoutineList[]>("dashboards.page_routines", { id });
  expect(origins).toMatchObject([{ origin: { agent_id: agent, conversation_id: chat.id }, routines: [] }]);
  const pageId = origins[0]!.page;

  // Daily, so only the button can start it during this test. It does nothing but answer in a chat.
  const save = (name: string, conversation: string) =>
    call<Routine>("routines.save", {
      title: name,
      schedule: { every: "1d" },
      do: { agent_id: agent, prompt, conversation_id: conversation },
    });
  const other = await call<Conversation>("conversations.create", {
    title: "Another private chat",
    agent_ids: [agent],
  });
  const elsewhere = await save("Count in another chat", other.id);
  const routine = await save(title, chat.id);
  const { revision } = await call<{ revision: string }>("routines.get", { id: elsewhere.id });
  await expect(
    call("routines.put_on_page", {
      dashboard_id: id,
      page: pageId,
      version: 1,
      routine_id: elsewhere.id,
      expected: revision,
    }),
  ).rejects.toThrow("This routine does not belong to the chat this page came from.");

  const runs = async () =>
    (await call<{ runs: { id: string; state: string }[] }>("workflows.runs", { routine_id: routine.id }))
      .runs;
  const changePage = async (text: string) => {
    const now = await call<Dashboard>("dashboards.get", { id });
    now.pages[0]!.widgets![0]!.options = { text };
    await call("dashboards.save", { id, version: now.version, title: now.title, pages: now.pages });
    await expect(page.getByText(text, { exact: true })).toBeVisible();
  };

  await page.goto(app.url + "/dashboards/" + id);
  const bar = page.getByRole("region", { name: "Routines on this page" });
  const run = bar.getByRole("button", { name: title, exact: true });
  const again = bar.getByRole("button", { name: `Check “${title}” again`, exact: true });
  const manage = page.getByRole("dialog", { name: "Routines on this page" });
  await bar.getByRole("button", { name: "Add a routine" }).click();
  await manage.getByRole("combobox", { name: "Routine" }).click();
  await expect(page.getByRole("option")).toHaveText([title]);
  await page.getByRole("option", { name: title, exact: true }).click();
  await expect(manage).toContainText(prompt);
  await manage.getByRole("button", { name: "Add to version 1" }).click();
  await expect(manage).toHaveCount(0);

  const asking = page.getByRole("dialog", { name: `Run “${title}” now?` });
  const unsure = page.getByRole("dialog", { name: "Could not confirm that it started" });
  await run.click();
  await expect(asking).toContainText(prompt);
  expect(presses).toEqual([]);
  expect(await runs()).toEqual([]);

  // The engine starts the run, and its answer never reaches the app.
  fault = "lose";
  await asking.getByRole("button", { name: "Run now" }).click();
  await expect(unsure).toContainText("does not start a second one");
  await expect.poll(runs, { timeout: 15_000 }).toMatchObject([{ state: "done" }]);
  const started = (await runs())[0]!.id;
  expect(thrownAway?.ok?.id).toBe(started);
  expect(presses).toMatchObject([{ dashboard_id: id, version: 1 }]);
  // Wait for the app to be back before pressing anything.
  await expect.poll(() => listening).toBeGreaterThan(droppedOn);

  // Even after the page moves on, pressing again asks about that same press.
  await unsure.getByRole("button", { name: "Not now" }).click();
  await changePage("Heat at seven.");
  await run.click();
  await unsure.getByRole("button", { name: "Try again" }).click();
  await expect(page.getByText("Routine started", { exact: true })).toBeVisible();
  await expect(unsure).toHaveCount(0);
  expect(presses).toHaveLength(2);
  expect(presses[1]).toEqual(presses[0]);
  expect(await runs()).toMatchObject([{ id: started }]);

  // A new press needs a new look at the new version.
  await expect(run).toHaveCount(0);
  await again.click();
  await expect(manage).toContainText("Added to version 1. Check it again to use it here.");
  await manage.getByRole("button", { name: "Add to version 2" }).click();
  await expect(manage).toHaveCount(0);

  // The page changes while this press is on its way. The engine itself turns it down.
  await run.click();
  fault = "hold";
  await asking.getByRole("button", { name: "Run now" }).click();
  await expect.poll(() => presses.length).toBe(3);
  await changePage("Heat at eight.");
  release!();
  await expect(
    asking.getByRole("alert").filter({ hasText: "Someone changed this dashboard since you opened it." }),
  ).toBeVisible();
  await expect(asking.getByRole("button", { name: "Run now" })).toBeDisabled();
  expect(presses[2]).toMatchObject({ dashboard_id: id, version: 2 });
  expect(presses[2]!.key).not.toBe(presses[0]!.key);
  await asking.getByRole("button", { name: "Not now" }).click();
  await expect(again).toBeVisible();
  await expect(run).toHaveCount(0);

  expect(await runs()).toMatchObject([{ id: started, state: "done" }]);
  expect(counted).toBe(1);
  const said = async (conversation: string) =>
    (await call<Message[]>("messages.list", { conversation_id: conversation }))
      .flatMap((m) => m.parts)
      .flatMap((p) => (p.type === "text" ? [p.text] : []));
  expect(await said(chat.id)).toContain("Twelve sample loaves.");
  expect(await said(other.id)).not.toContain("Twelve sample loaves.");
  expect(await call("receipts.list")).toEqual([]);
  expect(app.ai.seen.every((key) => key === KEYS.good)).toBe(true);
  await onlyStandIn();
});
