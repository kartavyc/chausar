import { fixedApprovalTools } from "@/contracts";
/**
 * One thing only the person can decide. Says what will happen, shows exactly what would go out,
 * and is answered where it stands: yes, no with a reason, or yes from now on within limits.
 */
import { ChevronDown, CircleQuestionMark, CircleSlash } from "lucide-react";
import { useEffect, useId, useMemo, useState } from "react";
import type { Approval, Effect, Money, Receipt, Remember, ShownChange } from "@/contracts";
import { useAction, useHas, useOp, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { said as engine } from "@/i18n/said";
import {
  Button,
  ErrorNote,
  Input,
  Field,
  Menu,
  type MenuItem,
  MoneyInput,
  type StateWords,
  Status,
  Time,
  advice,
  useNow,
  cx,
  money,
} from "@/kit";
import { openPanel } from "@/shell/panel";
import { Settle } from "@/features/activity/settle";
import { agentName } from "@/features/agents/names";
import { useCan, useOwner } from "@/shell/role";
import { Link } from "@/shell/router";
import { Face, useWho } from "@/features/agents/use-agents";
import { useWideAsk } from "@/features/permissions/grant";
import { Destination, useNotConnected } from "./destination";
import { EditWords, Payload, Rest, asRecord, canEdit, isPaidGeneration, unchanged } from "./payload";
import { Again, changedAfterYes } from "./again";
import { keepAnswered } from "./waiting";
import { type OnScreen, READ_MS, answerOf, firstOnScreen, isEdited, onScreen, readYet } from "./answer";
import { useEdited } from "./edited";
import { Place } from "./place";
import { ChangedList } from "./shown";
import { EmailReview, emailKind } from "./email";
import { mcpBatch } from "./mcp-batch";
import { BatchChoices, batchChoices, removedNote, sameBatchReview, withoutActions } from "./mcp-batch-edit";
import { ExecutorReview, executorPaths } from "./executor";
import { connectedSend, EditMessage, messageFields, sameMessageReview } from "./message-fields";
import { useMailConfirmation } from "./member-mail";
import { OwnPermissionOutcome, ownPermissionStanding } from "./own-permission";
import { hasRemainingProfileChanges, RemainingProfileChanges } from "./profile-review";
import { OWN } from "./own-request";
import {
  aboutPermissionChange,
  aboutProfile,
  aboutSideWork,
  alwaysFor,
  changedAddress,
  covers,
  heading,
  isOrdinaryFileWrite,
} from "./who";

const ended: Record<Exclude<Approval["state"], "pending">, Standing> = {
  approved: ["quiet", "Approved, awaiting result"],
  done: ["done", "Done"],
  failed: ["trouble", "This did not work"],
  declined: ["quiet", "You said no", CircleSlash],
  expired: ["quiet", "Not answered in time", CircleSlash],
  withdrawn: ["quiet", "No longer needed", CircleSlash],
};
const past: Partial<Record<Effect, string>> = {
  send: "Sent",
  publish: "Published",
  spend: "Paid",
  delete: "Deleted",
};
type Standing = StateWords[string];
/** How it went, once answered. A yes is only "done" when the result is in. */
function standing(a: Approval, receipt: Receipt | undefined): Standing {
  const decision = ownPermissionStanding(a);
  if (decision) return decision;
  if (a.state === "done" && aboutSideWork(a.tool)) return ["done", "Side work accepted"];
  if (aboutProfile(a.tool) && a.state === "done")
    return [
      "done",
      hasRemainingProfileChanges(a) ? "Reviewed profile changes saved" : "Profile changes saved",
    ];
  if (aboutProfile(a.tool) && a.state === "declined")
    return ["quiet", "Profile changes rejected", CircleSlash];
  if (
    a.state === "done" &&
    a.tool === "inbox.send" &&
    a.facts.connector === "mail" &&
    asRecord(a.result).state === "queued"
  ) {
    return ["done", "Email confirmed"];
  }
  // A yes to a generation only places the order. What was charged, if anything, is known later or never.
  const completed =
    a.tool === "mail.move"
      ? "Emails moved"
      : isPaidGeneration(a)
        ? "Order approved"
        : (past[a.effect] ?? "Done");
  if (a.state === "pending") return ["working", "Doing it now"];
  if (a.state === "failed" && asRecord(a.result).code === "uncertain") {
    // A receipt can cover just one part of an operation.
    if (receipt?.state === "confirmed") return ["quiet", "Receipt confirmed. Check the full result."];
    if (receipt?.state === "not_done") return ["quiet", "This did not happen", CircleSlash];
    return ["needs", "Please check", CircleQuestionMark];
  }
  if (changedAfterYes(a)) return ["quiet", "Not done, because it changed", CircleSlash];
  if (a.state === "done" && ["browser.pay", "browser.send", "browser.publish"].includes(a.tool))
    return ["quiet", "Browser action completed. Check the outcome on the site."];
  if (a.state === "done") return ["done", completed];
  return ended[a.state];
}
/** The receipt to check when nobody can tell whether an approved action happened. */
function unsure(a: Approval): string | undefined {
  const r = asRecord(a.result);
  const id = asRecord(r.data).receipt_id;
  return r.code === "uncertain" && typeof id === "string" ? id : undefined;
}

const toPerson: Partial<Record<Effect, string>> = {
  send: "Always allow messages to {who}",
  spend: "Always allow paying {who}",
  publish: "Always allow posting to {who}",
};

/** The verb on the button says what pressing it does. */
export function yesLabel(a: Pick<Approval, "effect" | "facts" | "tool">): string {
  const paths = executorPaths(a);
  if (paths) return paths.length > 1 ? t("Approve all {n} once", { n: paths.length }) : t("Allow once");
  const batch = mcpBatch(a);
  if (batch) {
    if (batch.actions.length > 1) return t("Approve all {n} once", { n: batch.actions.length });
    return batch.actions[0]?.name === "TWITTER_CREATION_OF_A_POST" ? t("Publish it") : t("Send it");
  }
  if (a.tool === OWN) return t("Allow once");
  if (aboutPermissionChange(a)) return t("Save permission change");
  if (aboutSideWork(a.tool)) return t("Start side work");
  if (aboutProfile(a.tool))
    return t(hasRemainingProfileChanges(a) ? "Save reviewed changes" : "Save changes");
  if (a.tool === "mail.move") return t("Move emails");
  if (isPaidGeneration(a)) return t("Approve order");
  const verbs: Partial<Record<Effect, string>> = {
    send: "Send it",
    publish: "Publish it",
    delete: "Delete it",
    admin: "Allow this",
  };
  // A price a page quotes is not named on the button: the page says what it is.
  if (a.effect === "spend" && a.tool === "browser.pay") return t("Allow possible payment");
  if (a.effect === "spend" && a.facts.quoted) return t("Pay");
  if (a.effect === "spend")
    return a.facts.amount ? t("Pay {amount}", { amount: money(a.facts.amount, { exact: true }) }) : t("Pay");
  return t(verbs[a.effect] ?? "Yes, do it");
}

// A routine may need a decision before anyone has opened its chat. Looking
// up the requesting run does not visit the conversation.
function RequestChat({ runId, agent, sideWork }: { runId: string; agent: string; sideWork: boolean }) {
  const can = useCan();
  const workspace = useWorkspace().id;
  const enabled = can("runs.get") && can("conversations.get") && can("messages.list");
  const { data: run, error } = useOp("runs.get", { id: runId }, { enabled });
  if (
    !enabled ||
    error ||
    !run ||
    run.id !== runId ||
    run.workspace_id !== workspace ||
    run.agent_id !== agent ||
    (sideWork
      ? run.kind !== "chat"
      : run.kind !== "ask" ||
        run.actor.kind !== "workflow" ||
        run.actor.step !== "work" ||
        !run.actor.workflow_id.startsWith("rtn_"))
  )
    return null;
  return (
    <Link
      className="text-sm text-link hover:underline"
      to={`/chat/${encodeURIComponent(run.conversation_id)}`}
    >
      {t("See the conversation")}
    </Link>
  );
}

type Mode = "ask" | "no" | "edit" | "always";

export function ApprovalCard({
  approval: given,
  all,
  said,
}: {
  approval: Approval;
  all?: boolean;
  /** It stands in what the agent said, so who asks and when is already there. */
  said?: boolean;
}) {
  const who = useWho();
  const { currency, id: workspace } = useWorkspace();
  // Its failures are said on the card itself, where the answer was given.
  const answer = useAction("approvals.answer", { quiet: true, onSuccess: keepAnswered });
  const confirmMail = useAction("tools.call", {
    quiet: true,
    onSuccess: (out) => keepAnswered(out as Approval),
  });
  const answerError = confirmMail.error ?? answer.error;
  const owner = useOwner();
  const mail = useMailConfirmation(
    given.id,
    owner === false &&
      (given.tool === "inbox.send" || given.tool === "mail.send") &&
      given.effect === "send" &&
      given.facts.connector === "mail" &&
      given.workspace_id === workspace &&
      given.state === "pending",
  );
  // Once answered here, follow it to the end.
  const native = given.tool === OWN;
  // A provider can stop waiting before the expiry, so read the actual state after a refusal.
  const live = useOp(
    "approvals.get",
    { id: given.id },
    { enabled: answer.isSuccess || (native && answer.error?.code === "not_allowed_now") },
  );
  const clock = useNow();
  // Refused because it changed since it was opened: the engine sent the new version with the refusal.
  const since = sinceSeen(answer.error);
  const newest = [
    given,
    answer.data,
    live.data,
    since?.approval,
    confirmMail.data as Approval | undefined,
    mail,
  ].reduce<Approval>(
    (newest, x) =>
      x &&
      x.id === given.id &&
      x.workspace_id === given.workspace_id &&
      (x.updated_at > newest.updated_at ||
        (x.updated_at === newest.updated_at && (x.state !== "pending" || newest.state === "pending")))
        ? x
        : newest,
    given,
  );
  // Past its time a request can no longer be answered (`approvals.answer`, 7 days): the clock says
  // so before anyone tries, and the engine if this computer's clock is behind.
  const late =
    newest.state === "pending" &&
    (newest.expires_at <= clock || (!native && answer.error?.code === "not_allowed_now"));
  const a: Approval = late ? { ...newest, state: "expired", updated_at: newest.expires_at } : newest;
  const sideWork = aboutSideWork(a.tool);
  const profile = aboutProfile(a.tool);
  const savingPermission = a.tool === "permissions.save";
  const fixed = savingPermission || fixedApprovalTools.has(a.tool);
  const check = unsure(a);
  const changed = changedAfterYes(a);
  const can = useCan();
  const readReceipt = !!check && can("receipts.get");
  const receipt = useOp("receipts.get", { id: check ?? "" }, { enabled: readReceipt });
  const evidence =
    readReceipt &&
    !receipt.error &&
    receipt.data?.id === check &&
    receipt.data.workspace_id === a.workspace_id
      ? receipt.data
      : undefined;
  const profileVisible = !profile || (owner === true && a.workspace_id === workspace);
  const canAnswer = useHas("approvals.answer") && owner === true && profileVisible;
  const canConfirmMail =
    owner === false && mail?.state === "pending" && !!a.facts.bound && mail.facts.bound === a.facts.bound;
  const [mode, setMode] = useState<Mode>("ask");
  // A yes for a service with no account connected could only fail: connecting comes first.
  const missing = useNotConnected(a);
  const [note, setNote] = useState("");
  const [draft, setInput] = useState<Record<string, unknown>>();
  const [editingBound, setEditingBound] = useState<string>();
  const [removed, setRemoved] = useState<readonly number[]>([]);
  const trimmed = useMemo(() => withoutActions(asRecord(a.input), removed), [a.input, removed]);
  const [remember, setRemember] = useState<Remember>("no");
  const [limit, setEach] = useState<Money | null>();
  const [day, setDay] = useState<Money | null>(null);
  const [month, setMonth] = useState<Money | null>(null);
  // What will be sent is what is on the card, whichever step the answer is at.
  const was = asRecord(a.input);
  const batch = mcpBatch(a);
  const executor = executorPaths(a);
  const connected = connectedSend(a) || Boolean(batch || executor);
  const canPreview = useHas("approvals.preview");
  const message = canAnswer && canPreview && a.workspace_id === workspace ? messageFields(a, was) : undefined;
  const choices = canAnswer && canPreview && a.workspace_id === workspace ? batchChoices(a) : undefined;
  // A refreshed permission proposal is the call on the card, even when its policy has a new object identity.
  const input =
    choices && editingBound && a.state === "pending"
      ? trimmed
      : savingPermission || a.state !== "pending" || (connected && (!editingBound || !message))
        ? was
        : (draft ?? was);
  const edited = isEdited(was, input);
  const { facts, looking, fresh, error: previewError, retry } = useEdited(a, input, edited);
  const email = emailKind(a);
  const mismatch =
    editingBound &&
    (editingBound !== a.facts.bound ||
      (choices
        ? edited && fresh && !sameBatchReview(a, removed, facts)
        : !message || (edited && fresh && !sameMessageReview(a, was, input, facts))));
  const read = useRead((email || batch) && fresh && !mismatch ? facts.bound : a.facts.bound);
  const unread = !readYet(read) && t("Read the new version first.");
  const now = edited ? { ...a, facts, input } : a;
  const each = limit === undefined ? (facts.amount ?? null) : limit;
  const back = () => setMode(edited || editingBound ? "edit" : "ask");
  const reply = (approve: boolean, as: Remember = "no") =>
    answer.mutate(
      answerOf(
        a,
        was,
        input,
        {
          approve,
          note:
            mode === "no" && !approve
              ? note
              : approve && choices && edited
                ? removedNote(removed, choices.actions.length)
                : undefined,
          remember: as,
          limits: { max_each: each, max_per_day: day, max_per_month: month },
        },
        edited ? facts.bound : read.read,
      ),
      // It stays where it was, saying so, instead of vanishing from the list.
      { onError: (e) => !native && e.code === "not_allowed_now" && keepAnswered({ ...a, state: "expired" }) },
    );
  const always = (as: Remember) => {
    // Money from now on always has a limit, so ask for it before remembering.
    if (a.effect === "spend") {
      setRemember(as);
      setMode("always");
    } else reply(true, as);
  };

  const checking = a.effect === "spend" ? t("Working out the new price") : t("Checking your changes");
  const blocked =
    (mismatch && batch && t("The request changed. Undo your changes and review it again.")) ||
    (mismatch && t("Check the message fields and account. Undo your changes if the request has changed.")) ||
    (profile && answer.error?.code === "conflict" && t("Ask the agent for a new proposal.")) ||
    unread ||
    (edited &&
      !fresh &&
      (looking
        ? checking
        : previewError
          ? engine(previewError.message)
          : t("Check the edit before approving.")));
  const name = who.actor(a.actor, { asking: true });
  // Everyone whose work this is, the acting agent first; "Always" says yes to them together.
  const team = useTeam(a);
  // Said beside the choice, because it is what the permission will cover, after any edit.
  const person = fresh ? covers(facts, input) : covers(a.facts, was, input);
  const may = connected || (edited && !fresh) ? { tool: false } : alwaysFor(a, facts, person);
  const filesThisHour = isOrdinaryFileWrite(a) && !blocked && !edited && !answer.isPending;
  const menu: MenuItem[] = [
    { label: t("Decline with a reason"), onSelect: () => setMode("no") },
    mode === "edit"
      ? {
          label: t("Undo my changes"),
          onSelect: () => {
            setInput(undefined);
            setRemoved([]);
            setEditingBound(undefined);
            setMode("ask");
          },
        }
      : !connected &&
        !email &&
        !fixed &&
        canEdit(was) && { label: t("Edit first"), onSelect: () => setMode("edit") },
    (may.same || may.tool) && "separator",
    filesThisHour && {
      label: t("Allow for one hour"),
      hint: t(
        "Approve this change and up to 10 more. {name} can create or replace any file in this workspace across chats, including linked folders. Repeating this won’t extend the time or limit. Revoke in Permissions.",
        { name },
      ),
      onSelect: () => reply(true, "file_hour"),
    },
    (may.same || may.tool) && { heading: t("From now on, without asking") },
    may.same && {
      label:
        "place" in may.same
          ? t("Always allow {place}", { place: may.same.place })
          : t(toPerson[a.effect] ?? "Always for {who}", { who: may.same.person }),
      hint:
        "place" in may.same
          ? t("This covers anyone it reaches there, not only this message.")
          : team
            ? t("When {others} asks {name}, this action only", { others: team.others, name: team.lead })
            : t("{name}, this action only", { name }),
      onSelect: () => always("same"),
    },
    may.tool && {
      label: team
        ? t("Always allow when {others} asks {name}", { others: team.others, name: team.lead })
        : person
          ? t("Always, to anyone")
          : t("Always"),
      hint: team
        ? person
          ? t("To anyone, this action only")
          : t("This action only")
        : t("{name}, this action only", { name }),
      onSelect: () => always("tool"),
    },
  ];
  // A yes to something this wide should be a decision, not the obvious press.
  const wide = useWideAsk(a.tool, a.input);
  const [tone, words, icon] = standing(a, evidence);
  const [inspect, setInspect] = useState(false);
  const details = useId();
  const history =
    said &&
    !all &&
    profileVisible &&
    a.state !== "pending" &&
    (Object.keys(was).length > 0 || !!a.facts.shown?.length || !!a.facts.amount);
  const open = profileVisible && (a.state === "pending" || all || (history && inspect));

  return (
    <article
      aria-label={heading(a)}
      className={cx(
        "min-w-0 rounded-lg border bg-surface wrap-anywhere",
        history ? "px-3 py-2.5" : "p-4 narrow:p-3",
        a.state === "pending" ? "border-line-strong shadow-[0_2px_6px_rgb(0_0_0/0.04)]" : "border-line",
      )}
    >
      <header className="flex items-start gap-3">
        {!said && <Face agent={who.agentOf(a.actor)} size={32} />}
        <div className="min-w-0 flex-1">
          <h3 className="wrap-anywhere">{heading(a, fresh ? facts.summary : null)}</h3>
          {!said && a.state === "pending" && a.workspace_id === workspace && a.actor.kind === "agent" && (
            <RequestChat runId={a.actor.run_id} agent={a.actor.agent_id} sideWork={sideWork} />
          )}
          <Destination approval={now} changed={changedAddress(a.facts, was, input)} fresh={fresh} />
          <p
            className={cx(
              "mt-0.5 flex flex-wrap items-center gap-1.5 text-sm text-fg2",
              said && !team && a.state === "pending" && "hidden",
            )}
            aria-live="polite"
          >
            {a.state === "pending" ? (
              team ? (
                t("{name}, for {others}", { name, others: team.others })
              ) : (
                name
              )
            ) : (
              <Status tone={tone} icon={icon}>
                {t(words)}
              </Status>
            )}
            <span aria-hidden>·</span>
            <Time at={a.state === "pending" ? a.created_at : a.updated_at} />
            {history && (
              <button
                type="button"
                aria-expanded={inspect}
                aria-controls={details}
                onClick={() => setInspect(!inspect)}
                className="rounded-sm text-sm underline underline-offset-2 hover:text-fg"
              >
                {inspect ? t("Hide details") : t("Request details")}
              </button>
            )}
          </p>
        </div>
      </header>
      <div className={cx("mt-3 empty:hidden narrow:pl-0", !said && "pl-11")}>
        <div id={details} className="empty:hidden">
          {open && !history && <Place approval={now} />}
          {open && canAnswer && executor && a.state === "pending" && <ExecutorReview approval={a} />}
          {open && isPaidGeneration(now) && (!edited || fresh) && (
            <p className="mb-2 text-sm font-medium">
              {facts.amount
                ? t("Estimated {amount}", {
                    amount: money(facts.amount, { exact: true }) + " " + facts.amount.currency,
                  })
                : t("The price is not known before it is made.")}
            </p>
          )}
          {!open ? null : history ? (
            <Payload approval={a} />
          ) : mode === "edit" && batch ? (
            <div className="flex flex-col gap-3">
              {choices && a.state === "pending" && editingBound === a.facts.bound && (
                <BatchChoices
                  batch={choices}
                  removed={removed}
                  onChange={setRemoved}
                  disabled={answer.isPending}
                />
              )}
              {/* Never the old set under new choices: only what the engine has looked at again. */}
              {mismatch && a.state === "pending" ? (
                <p role="status">{t("The request changed. Undo your changes and review it again.")}</p>
              ) : !edited || fresh ? (
                <Payload approval={now} all={all} />
              ) : (
                looking && (
                  <p role="status" className="text-sm text-mute">
                    {checking}
                  </p>
                )
              )}
            </div>
          ) : mode === "edit" ? (
            <div className="flex flex-col gap-3">
              {connected ? (
                a.state === "pending" &&
                message &&
                editingBound === a.facts.bound && (
                  <EditMessage
                    fields={message.fields}
                    input={input}
                    onChange={setInput}
                    disabled={answer.isPending}
                  />
                )
              ) : (
                <EditWords input={input} onChange={setInput} />
              )}
              {email && (fresh || !edited) && !mismatch ? (
                <EmailReview approval={now} />
              ) : (
                <Rest approval={now} rest={connected ? Object.entries(input) : unchanged(input)} />
              )}
            </div>
          ) : (
            <Payload approval={now} all={all} looking={looking} />
          )}
        </div>
        {/* The engine's reason it asks: what the owner weighs the answer against. */}
        {a.state === "pending" &&
          a.because &&
          (!(batch || executor) || a.because !== "Changing what Chausar may do always needs you.") && (
            <p className="mt-3 text-sm wrap-anywhere text-mute">{engine(a.because)}</p>
          )}
        {a.state !== "pending" ? (
          <>
            {profile && profileVisible && a.state === "done" && !open && (
              <RemainingProfileChanges approval={a} />
            )}
            {native && <OwnPermissionOutcome approval={a} compact={!open} />}
            {a.answer_note && <p className={cx("text-fg2", open && "mt-3")}>{a.answer_note}</p>}
            {profile && changed ? (
              profileVisible && (
                <p className="text-fg2">
                  {t("The profile or AI account changed. Ask the agent for a new proposal.")}
                </p>
              )
            ) : changed ? (
              <Again approval={a} what={changed} />
            ) : (
              profileVisible && a.state === "failed" && !check && <Trouble result={a.result} />
            )}
            {evidence && <Settle receipt={evidence} />}
            {readReceipt && receipt.error && (
              <ErrorNote error={receipt.error} onRetry={() => void receipt.refetch()} className="mt-2" />
            )}
            {check && !evidence && (
              <p className="mt-2 text-sm text-fg2">{t("Check the outcome before repeating this action.")}</p>
            )}
          </>
        ) : canConfirmMail ? (
          <div className="mt-3.5">
            <Button
              kind="primary"
              busy={confirmMail.isPending}
              why={unread}
              onClick={() =>
                confirmMail.mutate({ name: "approvals.confirm_mail", input: { id: a.id, seen: read.read } })
              }
            >
              {t("Send this email")}
            </Button>
          </div>
        ) : !canAnswer ? (
          owner === false && <p className="mt-3 text-sm text-mute">{t("Only the owner can answer this.")}</p>
        ) : mode === "no" ? (
          <form
            className="mt-3.5 flex flex-wrap gap-2"
            onSubmit={(e) => {
              e.preventDefault();
              reply(false);
            }}
          >
            <Input
              autoFocus
              className="min-w-52 flex-1"
              value={note}
              onChange={(e) => setNote(e.target.value)}
              placeholder={t("Why not? (optional)")}
              aria-label={t("Reason for saying no")}
            />
            <Button type="submit" kind="danger" busy={answer.isPending}>
              {t("Say no")}
            </Button>
            <Button kind="ghost" onClick={back}>
              {t("Back")}
            </Button>
          </form>
        ) : mode === "always" ? (
          <div className="mt-3.5 flex flex-col gap-3">
            <p className="font-medium">
              {remember === "same" && person
                ? t("Let {name} pay {who} without asking, up to", { name, who: person })
                : t("Let {name} do this without asking, up to", { name })}
            </p>
            <div className="flex flex-wrap gap-3">
              <Field label={t("Each time")} className="w-40">
                <MoneyInput value={each} currency={facts.amount?.currency ?? currency} onChange={setEach} />
              </Field>
              <Field label={t("In a day")} className="w-40">
                <MoneyInput value={day} currency={facts.amount?.currency ?? currency} onChange={setDay} />
              </Field>
              <Field label={t("In a month")} className="w-40">
                <MoneyInput value={month} currency={facts.amount?.currency ?? currency} onChange={setMonth} />
              </Field>
            </div>
            <div className="flex flex-wrap gap-2">
              <Button
                kind="primary"
                busy={answer.isPending}
                why={blocked || (!each && !day && !month && t("Set at least one limit."))}
                onClick={() => reply(true, remember)}
              >
                {yesLabel(now)}
              </Button>
              <Button kind="ghost" onClick={back}>
                {t("Back")}
              </Button>
            </div>
          </div>
        ) : missing ? (
          <div className="mt-3.5 flex flex-col gap-2">
            <p>
              {t("{name} is not connected yet. Connect it, and this is asked again with its price.", {
                name: missing.name,
              })}
            </p>
            <div className="flex flex-wrap items-center gap-2">
              <Button kind="primary" onClick={() => openPanel("connector", missing.id)}>
                {t("Connect {name}", { name: missing.name })}
              </Button>
              <Button disabled={answer.isPending} onClick={() => reply(false)}>
                {t("No")}
              </Button>
              <Button kind="ghost" disabled={answer.isPending} onClick={() => setMode("no")}>
                {t("Decline with a reason")}
              </Button>
            </div>
          </div>
        ) : (
          <div className="mt-4 flex flex-wrap items-center gap-2">
            <Button
              className="h-auto! min-h-8 max-w-full whitespace-normal! wrap-anywhere"
              kind={wide || a.tool === "browser.pay" ? "plain" : "primary"}
              busy={answer.isPending}
              why={blocked}
              onClick={() => reply(true)}
            >
              {yesLabel(now)}
            </Button>
            {!fixed && mode !== "edit" && (choices || (email && (connected ? message : canEdit(was)))) && (
              <Button
                disabled={answer.isPending}
                onClick={() => {
                  if (connected && a.facts.bound) {
                    setEditingBound(a.facts.bound);
                    setInput(was);
                    setRemoved([]);
                  }
                  setMode("edit");
                }}
              >
                {choices ? t("Choose actions") : t("Edit first")}
              </Button>
            )}
            <Button disabled={answer.isPending} onClick={() => reply(false)}>
              {profile ? t("Reject") : native ? t("Decline permission") : t("No")}
            </Button>

            {!answer.isPending && (
              <Menu
                align="start"
                label={t("More answers")}
                items={menu}
                trigger={
                  <Button kind="ghost">
                    {t("More")}
                    <ChevronDown size={15} aria-hidden />
                  </Button>
                }
              />
            )}
          </div>
        )}
        {previewError ? (
          <ErrorNote error={previewError} onRetry={retry} className="mt-3" />
        ) : since && a.state === "pending" ? (
          <div className="mt-3" role="status">
            <p className="font-medium">
              {t("This has changed since you opened it. Read it again before you answer.")}
            </p>
            <ChangedList changes={since.changes} />
          </div>
        ) : (
          answerError && a.state === "pending" && <ErrorNote error={answerError} className="mt-3" />
        )}
      </div>
    </article>
  );
}

function Trouble({ result }: { result: unknown }) {
  const { code, message, recovery, data } = asRecord(result);
  const { connector } = asRecord(data);
  if (typeof message !== "string") return null;
  return (
    <>
      <p className="text-fg2">
        {engine(message)} {typeof recovery === "string" && advice(recovery)}
      </p>
      {code === "auth_required" && typeof connector === "string" && (
        <Button className="mt-3" onClick={() => openPanel("connector", connector)}>
          {t("Connect it")}
        </Button>
      )}
    </>
  );
}

/** A refusal because the request changed after it was opened: the new version and what changed. */
function sinceSeen(error: unknown): { approval: Approval; changes: ShownChange[] } | undefined {
  const e = asRecord(error);
  const data = asRecord(e.data);
  if (e.code !== "conflict" || data.changed !== "since_seen" || !data.approval) return undefined;
  return { approval: data.approval as Approval, changes: (data.changes as ShownChange[] | undefined) ?? [] };
}

/** Names of the other agents in this work, or nothing when one agent (or none) asks. */
function useTeam(a: Approval): { lead: string; others: string } | null {
  const who = useWho();
  const ids = a.agents;
  if (ids.length < 2) return null;
  const [first, ...rest] = ids.map((id) => agentName(who.byId.get(id)));
  return { lead: first ?? t("An agent"), others: rest.join(", ") };
}

/** The version that has been on the screen long enough to be read (`answer.ts`, `onScreen`). */
function useRead(bound?: string | null): OnScreen {
  const [s, setS] = useState(() => firstOnScreen(bound));
  // Never let a timer for a prior version mark the new one as read.
  useEffect(() => {
    if (s.showing === bound) return;
    const now = Date.now();
    const frame = requestAnimationFrame(() => setS((x) => onScreen(x, bound, now)));
    return () => cancelAnimationFrame(frame);
  }, [bound, s.showing]);
  useEffect(() => {
    if (s.showing !== bound || readYet(s)) return;
    const left = Math.max(0, READ_MS - (Date.now() - s.since)) + 10;
    const wait = setTimeout(() => setS((x) => onScreen(x, x.showing, Date.now())), left);
    return () => clearTimeout(wait);
  }, [s, bound]);
  // Until the effect has run, a version that has only just arrived is not read either.
  return s.showing === bound ? s : { read: s.read, showing: bound, since: 0 };
}
