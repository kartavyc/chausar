import { readdir, readFile } from "node:fs/promises";
import { join, relative } from "node:path";
import { DatabaseSync } from "node:sqlite";
import { fileURLToPath } from "node:url";
import type { Page } from "@playwright/test";
import type { Ops, UpdateInput } from "../../src/contracts";
import { expect, KEYS, test, type Stage } from "./fixtures";
import { standInMail } from "./mail-stand-in";

const catalogRef = { kind: "playbook", id: "job-search-service", source: "chausar" } as const;
const title = "Job search desk for people changing jobs";
const editedTitle = "Our desk's fee letter";
const replyAddress = "candidate@job-desk.example";
const feeWords = "The service fee is three thousand rupees.";
const interrupted = "The update review was interrupted.";

// Use the same pre-bind work as the engine's job_search_update test. The rest of
// the service comes from the checked-in package, without a second copy on disk.
async function legacyFiles() {
  const folder = fileURLToPath(new URL("../../../playbooks/job-search-service/", import.meta.url));
  const files: Record<string, string> = {};
  for (const entry of await readdir(folder, { recursive: true, withFileTypes: true })) {
    if (!entry.isFile() || entry.name.startsWith(".")) continue;
    const path = join(entry.parentPath, entry.name);
    files[relative(folder, path).split(/[/\\]/).join("/")] = await readFile(path, "utf8");
  }
  files["playbook.yaml"] = files["playbook.yaml"]!.replace(/^version: 1\.0\.1$/m, "version: 1.0.0");
  files["objects.yaml"] = files["objects.yaml"]!.replace(/^.*\{name: fee_charge,.*\}\n/m, "");
  const input = { id: "record", label: "Candidate file", kind: "text", required: true };
  const start = { id: "start", title: "Start", kind: "trigger", config: { on: "manual" } };
  const step = (id: string, tool: string, input: object) => ({
    id,
    title: id,
    kind: "tool",
    config: { tool, input },
  });
  const record = "{{ trigger.record }}";
  files["workflows/client-replies.json"] = JSON.stringify({
    id: "client-replies",
    title: "Read what a candidate writes",
    definition: {
      settings: { max_running: 1 },
      inputs: [input],
      nodes: [
        start,
        step("note", "objects.update", { id: record, fields: { asked: "fee" } }),
        step("customer", "objects.create", {
          type: "customer",
          fields: { name: "Legacy candidate", email: replyAddress },
        }),
        step("fee_yes", "objects.update", {
          id: record,
          fields: { fee_agreed_on: "2026-12-23", customer: "{{ nodes.customer.output.id }}" },
        }),
      ],
      edges: [
        { from: "start", to: "note" },
        { from: "note", to: "customer" },
        { from: "customer", to: "fee_yes" },
      ],
    },
  });
  files["workflows/say-the-fee.json"] = JSON.stringify({
    id: "say-the-fee",
    title: "Tell a candidate the fee",
    definition: {
      inputs: [input],
      nodes: [
        start,
        step("say", "careers.terms_say", { term: "price" }),
        step("fee_send", "outreach.start", {
          recipient: { channel: "email", address: replyAddress },
          from: { connection_id: "{{ settings.params.desk_mailbox }}" },
          purpose: "service",
          approval: "each",
          about: { type: "js_client", id: record },
          basis: { type: "js_client", id: record },
          steps: [{ subject: "About our fee", text: "{{ nodes.say.output.text }}" }],
        }),
      ],
      edges: [
        { from: "start", to: "say" },
        { from: "say", to: "fee_send" },
      ],
    },
  });
  return files;
}

function inWorkspace(app: Stage, ws: string) {
  return <Op extends keyof Ops>(op: Op, input: Ops[Op]["input"]) =>
    app.call(op, input, ws) as Promise<Ops[Op]["output"]>;
}

function part(book: Ops["playbooks.installation"]["output"], key: string) {
  const id = book.items.find((item) => item.key === key)?.id;
  if (!id) throw new Error("Missing playbook part " + key);
  return id;
}

// The current sending guard refuses the old fee workflow. Restore the draft
// author and the step input a completed 1.0.0 run would have recorded.
function restoreLegacyDraftHistory(
  home: string,
  ws: string,
  draft: string,
  workflow: string,
  run: string,
  input: Ops["outreach.start"]["input"],
) {
  const db = new DatabaseSync(join(home, "chausar.sqlite"));
  try {
    db.exec("PRAGMA busy_timeout = 4000; BEGIN IMMEDIATE");
    const author = db.prepare("UPDATE outreach_sequences SET created_by=? WHERE workspace_id=? AND id=?");
    const step = db.prepare(
      "UPDATE workflow_steps SET pinned=0, input=? WHERE workspace_id=? AND run_id=? AND node_id='fee_send' AND pinned=1 AND state='done'",
    );
    expect(Number(author.run("workflow:" + workflow, ws, draft).changes)).toBe(1);
    expect(Number(step.run(JSON.stringify({ tool: "outreach.start", input }), ws, run).changes)).toBe(1);
    db.exec("COMMIT");
  } finally {
    db.close();
  }
}

// Only interrupt dry-run replies while requested. All successful previews and
// the update itself go to the real engine through the same connection as the app.
async function monitorUpdate(page: Page, engineUrl: string) {
  const update = {
    interrupt: false,
    beforeApply: undefined as (() => Promise<void>) | undefined,
    fingerprints: [] as string[],
    applies: [] as UpdateInput[],
    previewsDuringApply: 0,
  };
  await page.routeWebSocket(engineUrl.replace(/^http/, "ws") + "/rpc", (socket) => {
    const server = socket.connectToServer();
    const previews = new Set<number>();
    const applying = new Set<number>();
    socket.onMessage(async (raw) => {
      const frame = JSON.parse(String(raw)) as { id: number; op?: string; input?: UpdateInput };
      if (frame.op === "playbooks.update" && frame.input) {
        if (frame.input.dry_run) {
          if (applying.size) update.previewsDuringApply++;
          if (update.interrupt) {
            socket.send(
              JSON.stringify({
                id: frame.id,
                error: { code: "conflict", message: interrupted, recovery: "Review the update again." },
              }),
            );
            return;
          }
          previews.add(frame.id);
        } else {
          applying.add(frame.id);
          update.applies.push(frame.input);
          const before = update.beforeApply;
          update.beforeApply = undefined;
          await before?.();
        }
      }
      server.send(raw);
    });
    server.onMessage((raw) => {
      const frame = JSON.parse(String(raw)) as { id?: number; ok?: { fingerprint?: string } };
      if (frame.id !== undefined) applying.delete(frame.id);
      if (frame.id !== undefined && previews.delete(frame.id) && frame.ok?.fingerprint) {
        update.fingerprints.push(frame.ok.fingerprint);
      }
      socket.send(raw);
    });
  });
  return update;
}

test("review and update an installed Job search desk without releasing superseded work", async ({
  fresh,
  page,
}) => {
  test.setTimeout(120_000);
  await fresh.call("providers.connect", { id: "openai", key: KEYS.good, base_url: fresh.ai.url });
  const ws = await fresh.workspace("Practice Careers Desk");
  const call = inWorkspace(fresh, ws);
  const mail = await standInMail();
  try {
    const { step: connected, connection_id: mailbox } = await call("connections.start", {
      connector: "mail",
      config: { plain: true, poll_seconds: 5 },
      values: mail.values("desk@job-desk.example"),
    });
    expect(connected).toBe("done");
    const setup = {
      files: await legacyFiles(),
      answers: {
        business_name: "Practice Careers Desk",
        owner_name: "Mira Example",
        city: "Pune",
        desk_mailbox: mailbox,
        form_link: "https://job-desk.example/join",
        payment_details: "Practice Careers Desk account",
        accounts_kept_years: "8",
      },
    };
    const preview = await call("playbooks.preview", setup);
    const installed = await call("playbooks.install", { ...setup, fingerprint: preview.fingerprint });
    expect(installed).toMatchObject({ state: "installed", version: "1.0.0" });
    const { installation } = installed;
    const replies = part(installed, "workflow:client-replies");
    const feeLetter = part(installed, "workflow:say-the-fee");
    const installedBook = () => call("playbooks.installation", { installation });
    // Exercise only the fee and reply workflows. Even if setup falls on a
    // scheduled minute, the workspace cannot read external sites.
    await call("permissions.save", {
      policy: { title: "Keep this desk local", rule: "deny", scope: { tools: ["browser.*", "web.*"] } },
    });
    await expect(call("playbooks.activate", { installation })).resolves.toMatchObject({ state: "active" });
    for (const item of installed.items) {
      if (item.kind === "routine" && item.id) await call("routines.pause", { id: item.id });
    }
    const catalogue = await call("market.get", catalogRef);
    expect(catalogue).toMatchObject({
      identity: { kind: "built_in" },
      installed: { installation, version: "1.0.0" },
      version: "1.0.1",
      update: "1.0.1",
    });
    const { path } = catalogue.about as { path: string };
    await expect(call("playbooks.update", { installation, path })).rejects.toThrow(
      /changed since the dry run/,
    );

    const buyer = await call("objects.create", { type: "customer", fields: { name: "Existing buyer" } });
    const agreed = await call("objects.create", {
      type: "js_client",
      fields: { name: "Existing agreement", customer: buyer.id, fee_agreed_on: "2026-12-20" },
    });
    const candidate = await call("careers.candidate_create", {
      name: "Waiting client",
      email: replyAddress,
      is_test: true,
    });
    const waiting = await call("objects.create", {
      type: "js_client",
      fields: {
        name: "Waiting client",
        candidate: candidate.id,
        ref: candidate.ref,
        email: replyAddress,
        service_email_confirmed: true,
      },
    });
    const draftInput = {
      recipient: { channel: "email", address: replyAddress },
      from: { connection_id: mailbox },
      purpose: "service",
      approval: "each",
      about: { type: "js_client", id: waiting.id },
      basis: { type: "js_client", id: waiting.id },
      steps: [{ subject: "About our fee", text: feeWords + " Do you agree?" }],
    } satisfies Ops["outreach.start"]["input"];
    const draft = await call("outreach.start", draftInput);
    const quote = await call("workflows.run", {
      id: feeLetter,
      input: { record: waiting.id },
      pins: { say: { is_set: true, text: feeWords }, fee_send: draft },
    });
    const readRun = (id: string) => call("workflows.run_get", { id });
    await expect.poll(async () => (await readRun(quote.id)).state).toBe("done");
    restoreLegacyDraftHistory(fresh.home, ws, draft.id, feeLetter, quote.id, draftInput);

    await call("permissions.save", {
      policy: {
        title: "Review the first reply",
        rule: "ask",
        scope: { tools: ["objects.update"], workflow_ids: [replies] },
      },
    });
    const first = await call("workflows.run", { id: replies, input: { record: waiting.id } });
    await expect
      .poll(async () => (await readRun(first.id)).waits.map((wait) => wait.kind))
      .toEqual(["approval"]);
    const pending = () => call("approvals.list", { state: "pending" });
    const question = (await pending()).find(
      (approval) => approval.actor.kind === "workflow" && approval.actor.run_id === first.id,
    );
    if (!question) throw new Error("The reply did not ask for approval");
    const second = await call("workflows.run", { id: replies, input: { record: waiting.id } });
    expect(second.state).toBe("queued");
    const readQuestion = () => call("approvals.get", { id: question.id });
    const readDraft = () => call("outreach.get", { id: draft.id });

    await page.route(/.*/, (route) =>
      new URL(route.request().url()).origin === fresh.url ? route.continue() : route.abort(),
    );
    const traffic = await monitorUpdate(page, fresh.url);
    await fresh.open(page, "/workflows/runs/" + first.id, ws);
    await expect(page.getByRole("button", { name: "See what it needs" })).toBeVisible();
    await page.goto(fresh.url + "/playbooks");
    await page.getByRole("button", { name: new RegExp(title) }).click();
    const reviewButton = page.getByRole("button", { name: "Review update to 1.0.1" });
    await reviewButton.click();
    const review = page.getByRole("dialog", { name: "Review playbook update" });
    const apply = review.getByRole("button", { name: "Update to 1.0.1" });
    const retirement = review.getByText(/Their pending questions and fee drafts/);
    await expect(review.getByText("Installed version 1.0.0. Available version 1.0.1.")).toBeVisible();
    await expect(retirement).toContainText("Review any waiting replies in your desk mailbox.");
    await expect(apply).toBeEnabled();
    const firstReview = traffic.fingerprints.at(-1);
    expect(firstReview).toBeTruthy();

    // Change a workflow while the dialog is open, so a real engine event
    // refreshes the preview. The failed response must supersede cached success.
    traffic.interrupt = true;
    await call("workflows.save", { id: feeLetter, title: editedTitle });
    await expect(review.getByRole("alert")).toContainText(interrupted);
    await expect(apply).toBeDisabled();
    await expect(retirement).toHaveCount(0);
    await expect(installedBook()).resolves.toMatchObject({ state: "active", version: "1.0.0" });
    await expect(readQuestion()).resolves.toMatchObject({ state: "pending" });
    expect((await readDraft()).steps.map((letter) => letter.state)).toEqual(["draft"]);
    expect(traffic.applies).toEqual([]);

    traffic.interrupt = false;
    await review.getByRole("button", { name: "Try again" }).click();
    await expect(retirement).toBeVisible();
    await expect(review.getByRole("alert")).toHaveCount(0);
    await expect(review.getByText(/you changed it, so yours stays/)).toBeVisible();
    await expect(apply).toBeEnabled();
    const recovered = traffic.fingerprints.at(-1);
    expect(recovered).toBeTruthy();
    expect(recovered).not.toBe(firstReview);

    // A newer successful preview also needs a fresh decision, even when the
    // summary still says that the owner's edited workflow will be kept.
    const check = review.getByRole("button", { name: "Check current changes" });
    await call("workflows.save", { id: feeLetter, title: "Our second draft" });
    await expect(review.getByRole("alert")).toContainText("This review is out of date");
    await expect(apply).toBeDisabled();
    expect(traffic.applies).toEqual([]);
    await check.click();
    await expect(apply).toBeEnabled();
    const superseded = traffic.fingerprints.at(-1);
    expect(superseded).not.toBe(recovered);

    // Race one more actual edit between pressing Update and the engine
    // receiving the request. The engine must reject the reviewed fingerprint.
    traffic.beforeApply = async () => {
      await call("workflows.save", { id: feeLetter, title: editedTitle });
    };
    await apply.press("Enter");
    await expect(review.getByRole("alert")).toContainText("This review is out of date");
    await expect(apply).toBeDisabled();
    await expect(installedBook()).resolves.toMatchObject({ state: "active", version: "1.0.0" });
    await expect(readQuestion()).resolves.toMatchObject({ state: "pending" });
    expect((await readDraft()).steps.map((letter) => letter.state)).toEqual(["draft"]);
    await check.click();
    await expect(retirement).toBeVisible();
    await expect(apply).toBeEnabled();
    expect(traffic.applies).toHaveLength(1);
    const reviewedFingerprint = traffic.fingerprints.at(-1);
    expect(reviewedFingerprint).toBeTruthy();
    expect(reviewedFingerprint).not.toBe(superseded);
    await apply.click();
    await expect(review.getByRole("status")).toHaveText("Working");
    await expect(apply).toBeDisabled();
    // The engine pauses the installed workflows and retires pending work before returning.
    await expect(review).toBeHidden({ timeout: 60_000 });
    await expect(page.getByText("Updated to 1.0.1", { exact: true }).first()).toBeVisible();
    const details = page.getByRole("complementary", { name: "Details" });
    await expect(details.getByRole("button", { name: "Open your business" })).toBeVisible();
    await expect(reviewButton).toHaveCount(0);
    expect(traffic.previewsDuringApply).toBe(0);
    expect(traffic.applies).toEqual([
      expect.objectContaining({ installation, fingerprint: superseded }),
      expect.objectContaining({ installation, fingerprint: reviewedFingerprint }),
    ]);

    const checkUpgraded = async () => {
      const book = await installedBook();
      expect(book).toMatchObject({ state: "active", version: "1.0.1" });
      expect(book.items.find((item) => item.key === "workflow:client-replies")).toMatchObject({
        id: replies,
        held: true,
      });
      const updatedReplies = await call("workflows.get", { id: replies });
      expect(updatedReplies.state).toBe("paused");
      expect(JSON.stringify(updatedReplies.definition)).toContain("playbooks.job_search_fee_bind");
      await expect(call("workflows.get", { id: feeLetter })).resolves.toMatchObject({ title: editedTitle });
      const runs = await call("workflows.runs", { workflow_id: replies });
      expect(runs.runs.map(({ id, state }) => ({ id, state }))).toEqual(
        expect.arrayContaining([
          { id: first.id, state: "cancelled" },
          { id: second.id, state: "cancelled" },
        ]),
      );
      expect(runs.runs).toHaveLength(2);
      await expect(readQuestion()).resolves.toMatchObject({ state: "withdrawn" });
      expect((await pending()).map(({ id }) => id)).not.toContain(question.id);
      expect((await readDraft()).steps.map((letter) => letter.state)).toEqual(["cancelled"]);
      const outreach = await call("outreach.list", { address: replyAddress });
      expect(outreach.sequences.map(({ id }) => id)).toEqual([draft.id]);
      await expect(call("objects.get", { id: agreed.id })).resolves.toMatchObject({
        fields: { customer: buyer.id, fee_agreed_on: "2026-12-20" },
      });
      const client = await call("objects.get", { id: waiting.id });
      expect(client.fields.customer ?? null).toBeNull();
      expect(client.fields.fee_agreed_on ?? null).toBeNull();
      const customers = await call("objects.query", { type: "customer", include_archived: true });
      expect(customers.rows?.map(({ id }) => id)).toEqual([buyer.id]);
      await expect(call("objects.query", { type: "invoice", include_archived: true })).resolves.toMatchObject(
        {
          total: 0,
        },
      );
      expect(mail.sent).toEqual([]);
    };
    await checkUpgraded();

    await fresh.kill();
    await fresh.restart();
    await fresh.open(page, "/playbooks", ws);
    await page.getByRole("button", { name: new RegExp(title) }).click();
    await expect(details.getByText(/Version 1\.0\.1/)).toBeVisible();
    await expect(details.getByRole("button", { name: "Open your business" })).toBeVisible();
    await expect(reviewButton).toHaveCount(0);
    await page.goto(fresh.url + "/workflows/runs/" + first.id);
    await expect(page.getByRole("main").getByText("Stopped", { exact: true }).first()).toBeVisible();
    await expect(page.getByRole("button", { name: "See what it needs" })).toHaveCount(0);
    await checkUpgraded();
    expect(traffic.applies).toHaveLength(2);
  } finally {
    await mail.stop();
  }
});
