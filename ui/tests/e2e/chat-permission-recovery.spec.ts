import { expect, test } from "@playwright/test";
import { existsSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import type { Input, OpName, Output } from "../../src/contracts";
import { startEngine } from "./engine";

const ui = process.env.CHAUSAR_UI ?? new URL("../../dist", import.meta.url).pathname;
const program = new URL("../fixtures/acp-permission-recovery.cjs", import.meta.url);
const command = /echo synthetic-acp-permission/;
const original = "Request the sample command twice.";
const review = "I checked the first sample. Its outcome is still unknown. Summarize the sample check only.";
const fresh = "Ask again for the cancelled sample permission.";

const words = {
  en: {
    send: "Send",
    composer: /Message /,
    allow: "Allow once",
    decline: "Decline permission",
    sent: "Permission sent",
    sentHelp: "Chausar sent the permission reply to the program. Check the run for tool activity.",
    cancelled: "Permission request cancelled",
    cancelledHelp: "Ask the agent for a new permission request if you still need this action.",
    declined: "Permission declined",
    openRun: "Open the run",
    reviewNote: "Review note",
    carryOn: "Carry on",
  },
  hi: {
    send: "भेजें",
    composer: /को संदेश लिखें/,
    allow: "एक बार अनुमति दें",
    decline: "अनुमति देने से मना करें",
    sent: "अनुमति भेजी गई",
    sentHelp: "Chausar ने प्रोग्राम को अनुमति का जवाब भेजा। टूल ने क्या किया, यह काम के विवरण में देखें।",
    cancelled: "अनुमति का अनुरोध रद्द हुआ",
    cancelledHelp: "अगर यह काम अब भी ज़रूरी है, तो एजेंट से फिर अनुमति माँगने को कहें।",
    declined: "अनुमति देने से मना किया गया",
    openRun: "काम का विवरण खोलें",
    reviewNote: "समीक्षा का नोट",
    carryOn: "आगे बढ़ाएँ",
  },
};

type JournalEntry = { session: string } & (
  | { kind: "prompt"; input: string[]; history: string[] }
  | { kind: "load" | "cancel" }
  | { kind: "request"; id: string }
  | { kind: "acted"; id: string }
  | { kind: "answer"; id: string; outcome: { outcome: string; optionId?: string } }
);

test.use({ viewport: { width: 1440, height: 900 } });

for (const language of ["en", "hi"] as const) {
  test(`identical ACP permission cards recover independently after restart (${language})`, async ({
    page,
  }) => {
    test.setTimeout(90_000);
    const w = words[language];
    const bare = mkdtempSync(join(tmpdir(), "chausar-permission-recovery-"));
    let app: Awaited<ReturnType<typeof startEngine>> | undefined;
    try {
      // Launch the synthetic program by absolute path, with no account or service address.
      const executable = join(bare, "permission-recovery-acp");
      writeFileSync(executable, `#!${process.execPath}\n${readFileSync(program, "utf8")}`, { mode: 0o700 });
      const engine = (app = await startEngine(0, {
        ui,
        env: { HOME: bare, PATH: "/usr/bin:/bin", SHELL: "/bin/sh", CHAUSAR_KEY: "file" },
      }));
      const call = <N extends OpName>(name: N, input: Input<N>, ws?: string) =>
        engine.call(name, input, ws) as Promise<Output<N>>;
      const { id: ws } = await call("workspaces.create", {
        name: "Permission samples",
        kind: "business",
        language,
      });
      const input = { name: "Sample ACP", command: executable };
      const response = await fetch(`${engine.url}/api/op/providers.add`, {
        method: "POST",
        headers: {
          authorization: `Bearer ${engine.token}`,
          "content-type": "application/json",
          "x-chausar-workspace": ws,
        },
        body: JSON.stringify(input),
      });
      const refusal = (await response.json()) as {
        ok?: Output<"providers.add">;
        error?: { code: string; data?: { need?: string; before_connect?: string } };
      };
      let provider = refusal.ok;
      if (!provider) {
        expect(refusal.error).toMatchObject({ code: "not_allowed_now", data: { need: "agreement" } });
        const warning = refusal.error?.data?.before_connect;
        expect(warning).toBeTruthy();
        const agreed = { ...input, agreed: true, reviewed_access: warning };
        provider = await call("providers.add", agreed, ws);
      }
      expect(provider).toMatchObject({ connected: true, state: "ready" });
      await call("providers.allow_work", { id: provider.id, allowed: true }, ws);
      const lead = (await call("agents.list", {}, ws)).find((agent) => agent.lead)!;
      const agent = await call(
        "agents.update",
        { id: lead.id, autonomy: "suggest", provider_id: provider.id },
        ws,
      );
      const chat = await call("conversations.create", { agent_ids: [agent.id] }, ws);
      const log = join(engine.home, "files", ws, agent.dir!, "permission-recovery.jsonl");
      const journal = (): JournalEntry[] =>
        existsSync(log)
          ? readFileSync(log, "utf8")
              .split("\n")
              .slice(0, -1)
              .map((line) => JSON.parse(line))
          : [];
      const approvals = () => call("approvals.list", {}, ws);
      const approval = (id: string) => call("approvals.get", { id }, ws);
      const runs = () => call("runs.list", { conversation_id: chat.id }, ws);
      const run = (id: string) => call("runs.get", { id }, ws);
      const refs = async () =>
        (await call("messages.list", { conversation_id: chat.id }, ws)).flatMap((message) =>
          message.parts
            .filter((part) => part.type === "card")
            .filter((part) => part.kind === "approval")
            .map((part, index) => ({ id: part.id, message: message.id, index })),
        );
      const cards = page.getByRole("article", { name: command });
      const card = ({ message, index }: Awaited<ReturnType<typeof refs>>[number]) =>
        page.locator(`[id="${message}"]`).getByRole("article", { name: command }).nth(index);
      const send = async (text: string) => {
        await page.getByRole("textbox", { name: w.composer }).fill(text);
        await page.getByRole("button", { name: w.send, exact: true }).click();
      };

      await page.addInitScript(
        ({ host, ws, language }) => {
          localStorage.setItem("chausar.workspace", JSON.stringify({ [host]: ws }));
          sessionStorage.setItem(`chausar.window-workspace.${host}`, ws);
          localStorage.setItem("chausar.prefs", JSON.stringify({ language }));
        },
        { host: new URL(engine.url).host, ws, language },
      );
      await page.goto(`${engine.url}/chat/${chat.id}#token=${engine.token}`);
      await send(original);
      await expect.poll(refs, { timeout: 25_000 }).toHaveLength(2);
      const originalRefs = await refs();
      const [first, second] = originalRefs;
      expect(first!.id).not.toBe(second!.id);
      const [a, b] = await Promise.all([approval(first!.id), approval(second!.id)]);
      expect(a.summary).toBe(b.summary);
      expect(a.facts.shown).toEqual(b.facts.shown);
      expect(a.facts.bound).not.toBe(b.facts.bound);
      const [initialRun] = await runs();
      const runId = initialRun!.id;
      for (const saved of [a, b]) {
        expect(saved).toMatchObject({
          tool: "runs.own_tool",
          state: "pending",
          native_permission_delivery: "waiting",
          actor: { kind: "agent", run_id: runId },
        });
      }
      const sent = card(first!);
      const cancelled = card(second!);
      const button = (name: string) => ({ name, exact: true });
      await expect(cards).toHaveCount(2);
      await expect(cancelled.getByRole("button", button(w.allow))).toBeEnabled();
      await sent.getByRole("button", button(w.allow)).click();
      await expect
        .poll(() => approval(a.id))
        .toMatchObject({ state: "done", native_permission_delivery: "sent" });
      await expect
        .poll(() => journal().map(({ kind }) => kind))
        .toEqual(["prompt", "request", "request", "answer", "acted"]);
      const beforeCrash = journal();
      const originalSession = beforeCrash[0]!.session;
      expect(beforeCrash.slice(1, 3)).toMatchObject([{ id: "original-a" }, { id: "original-b" }]);
      const accepted = beforeCrash.find((entry) => entry.kind === "answer")!;
      const acted = beforeCrash.find((entry) => entry.kind === "acted")!;
      expect(["original-a", "original-b"]).toContain(accepted.id);
      expect(accepted.outcome).toEqual({ outcome: "selected", optionId: "yes" });
      expect(acted.id).toBe(accepted.id);
      expect(await approval(b.id)).toMatchObject({ state: "pending", native_permission_delivery: "waiting" });
      await expect(cancelled.getByRole("button", button(w.allow))).toBeEnabled();
      expect(await run(runId)).toMatchObject({ state: "working", turn: 1 });

      await engine.kill();
      await engine.restart();
      await expect
        .poll(() => run(runId), { timeout: 50_000 })
        .toMatchObject({
          state: "failed",
          turn: 1,
          error: { code: "uncertain" },
        });
      await expect
        .poll(() => approval(b.id))
        .toMatchObject({ state: "withdrawn", native_permission_delivery: "cancelled" });
      expect(await approval(a.id)).toMatchObject({ state: "done", native_permission_delivery: "sent" });
      expect(await refs()).toEqual(originalRefs);
      await page.reload();
      const originalCards = async () => {
        await expect(sent.getByText(w.sent, { exact: true })).toBeVisible();
        await expect(sent.getByText(w.sentHelp, { exact: true })).toBeVisible();
        await expect(sent.getByText(w.cancelled, { exact: true })).toHaveCount(0);
        await expect(cancelled.getByText(w.cancelled, { exact: true })).toBeVisible();
        await expect(cancelled.getByText(w.cancelledHelp, { exact: true })).toBeVisible();
        await expect(cancelled.getByText(w.sent, { exact: true })).toHaveCount(0);
        for (const originalCard of [sent, cancelled]) {
          await expect(originalCard.getByRole("button", button(w.allow))).toHaveCount(0);
          await expect(originalCard.getByRole("button", button(w.decline))).toHaveCount(0);
        }
      };
      await expect(cards).toHaveCount(2);
      await originalCards();
      expect(journal()).toEqual(beforeCrash);

      // The delivered reply leads to a review of the run. The cancelled request stays closed.
      await sent.getByRole("button", button(w.openRun)).click();
      const note = page.getByRole("textbox", button(w.reviewNote));
      const carry = page.getByRole("button", button(w.carryOn));
      await expect(carry).toBeDisabled();
      await note.fill("   ");
      await expect(carry).toBeDisabled();
      expect(journal()).toEqual(beforeCrash);
      await note.fill(review);
      await carry.click();
      await expect(
        page.getByRole("log").getByText("The sample check is recorded.", { exact: true }),
      ).toBeVisible({
        timeout: 25_000,
      });
      await expect.poll(() => run(runId)).toMatchObject({ state: "done", turn: 2 });
      expect(await refs()).toEqual(originalRefs);
      expect(await approvals()).toHaveLength(2);
      await originalCards();
      const continuation = journal().slice(beforeCrash.length);
      expect(continuation.map(({ kind }) => kind)).toEqual(["prompt"]);
      const [continued] = continuation;
      if (continued?.kind !== "prompt") throw Error("Expected one ACP continuation prompt");
      expect(continued.session).not.toBe(originalSession);
      expect(continued.input.join("\n")).toContain(review);
      expect(continued.input.join("\n")).toContain(
        "Do not repeat the action while its outcome is uncertain.",
      );
      expect(continued.input.join("\n")).not.toContain(original);
      expect(continued.history.join("\n")).toContain(original);

      // Following the second card's guidance only creates a new request after a new chat message.
      await page.reload();
      await send(fresh);
      await expect.poll(refs, { timeout: 25_000 }).toHaveLength(3);
      const newRef = (await refs()).find(({ id }) => id !== a.id && id !== b.id)!;
      const newApproval = await approval(newRef.id);
      expect(newApproval).toMatchObject({
        summary: a.summary,
        state: "pending",
        native_permission_delivery: "waiting",
      });
      expect(newApproval.facts.bound).not.toBe(b.facts.bound);
      const newCard = card(newRef);
      await expect(cards).toHaveCount(3);
      await newCard.getByRole("button", button(w.decline)).click();
      await expect(page.getByText("The new sample permission was answered.", { exact: true })).toBeVisible({
        timeout: 25_000,
      });
      await expect(newCard.getByText(w.declined, { exact: true })).toBeVisible();
      expect(await approval(newRef.id)).toMatchObject({
        state: "declined",
        native_permission_delivery: "withheld",
      });
      expect(await approval(a.id)).toMatchObject({ state: "done", native_permission_delivery: "sent" });
      expect(await approval(b.id)).toMatchObject({
        state: "withdrawn",
        native_permission_delivery: "cancelled",
      });
      expect((await refs()).filter(({ id }) => id === a.id || id === b.id)).toEqual(originalRefs);
      await originalCards();

      const after = journal();
      const requests = after.filter((entry) => entry.kind === "request");
      expect(requests).toHaveLength(3);
      const newRequest = requests[2]!;
      expect(newRequest.id).toMatch(/^fresh-/);
      expect(after.filter(({ kind }) => kind === "answer")).toEqual([
        accepted,
        {
          kind: "answer",
          session: newRequest.session,
          id: newRequest.id,
          outcome: { outcome: "selected", optionId: "no" },
        },
      ]);
      expect(after.filter(({ kind }) => kind === "acted")).toEqual([acted]);
      expect(after.filter(({ kind }) => kind === "prompt")).toHaveLength(3);
      expect(after.filter(({ session }) => session === originalSession)).toEqual(beforeCrash);
    } finally {
      await app?.kill();
      app?.stop();
      rmSync(bare, { recursive: true, force: true });
    }
  });
}
