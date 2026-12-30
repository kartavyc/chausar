import { fixedApprovalTools } from "@/contracts";
/**
 * One thing only the person can decide. Says what will happen, shows exactly what would go out,
 * and is answered where it stands: yes, no with a reason, or yes from now on within limits.
 */
import { ChevronDown } from "lucide-react";
import { useEffect, useId, useMemo, useRef, useState } from "react";
import type { Approval, Effect, Money, Remember, ShownChange } from "@/contracts";
import { useAction, useHas, useOp, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { said as engine } from "@/i18n/said";
import { Button, ErrorNote, Input, Field, Menu, type MenuItem, MoneyInput, advice, cx, money } from "@/kit";
import { openPanel } from "@/shell/panel";
import { Settle } from "@/features/activity/settle";
import { agentName } from "@/features/agents/names";
import { useCan, useOwner } from "@/shell/role";
import { REPLY_CHANGE, ReplyChangeReview } from "./reply-change";
import { FutureAccess } from "./future-access";
import { Summary } from "./summary";
import { useWho } from "@/features/agents/use-agents";
import { useWideAsk } from "@/features/permissions/grant";
import { Destination, useNotConnected } from "./destination";
import { EditWords, Payload, Rest, asRecord, canEdit, isPaidGeneration, unchanged } from "./payload";
import { Again, changedAfterYes } from "./again";
import { latestDecision, useDecisions, useSubmitting } from "./waiting";
import { type OnScreen, READ_MS, answerOf, firstOnScreen, isEdited, onScreen, readYet } from "./answer";
import { useEdited } from "./edited";
import { Place } from "./place";
import { ChangedList } from "./shown";
import { EmailReview, incompleteMail } from "./email";
import { mcpBatch } from "./mcp-batch";
import { BatchChoices, batchChoices, removedNote, sameBatchReview, withoutActions } from "./mcp-batch-edit";
import { ExecutorReview, executorPaths } from "./executor";
import { connectedSend, EditMessage, messageFields, sameMessageReview } from "./message-fields";
import { useMailConfirmation } from "./member-mail";
import { OwnPermissionOutcome } from "./own-permission";
import { hasProfilePicture, ProfilePictureReview } from "./profile-picture";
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
  privateReply,
  unavailableFile,
} from "./who";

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
export function yesLabel(
  a: Pick<Approval, "effect" | "facts" | "tool"> & Partial<Pick<Approval, "actor" | "input">>,
): string {
  if (a.tool === REPLY_CHANGE) {
    if (a.effect === "delete")
      return asRecord(a.input).clear_signature === true ? t("Clear signature") : t("Remove saved reply");
    return t("Save changes");
  }
  if (privateReply(a)) return t("Allow once");
  const paths = executorPaths(a);
  if (paths) return paths.length > 1 ? t("Approve all {n} once", { n: paths.length }) : t("Allow once");
  const batch = mcpBatch(a);
  if (batch) {
    if (batch.actions.length > 1) return t("Approve all {n} once", { n: batch.actions.length });
    return batch.actions[0]?.name === "TWITTER_CREATION_OF_A_POST" ? t("Publish it") : t("Send it");
  }
  if (a.tool === "terminals.run") return t("Run once");
  if (a.tool === OWN) return t("Allow once");
  if (aboutPermissionChange(a)) return t("Save permission change");
  if (aboutSideWork(a.tool)) return t("Start side work");
  if (aboutProfile(a.tool))
    return t(hasRemainingProfileChanges(a) ? "Save reviewed changes" : "Save changes");
  if (a.tool === "mail.move") return t("Move emails");
  if (isPaidGeneration(a)) {
    const quoteOnly = a.facts.shown?.some(
      (row) =>
        !row.written &&
        row.label === "After your yes" &&
        row.text === "Nothing is sent yet: the price is shown, and sending is asked again.",
    );
    return quoteOnly ? t("Check the new price") : t("Approve order");
  }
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

const noEdit: Record<string, unknown> = {};

type Mode = "ask" | "no" | "edit" | "always";

export function ApprovalCard({
  approval: given,
  all,
  said,
  primary = true,
}: {
  approval: Approval;
  all?: boolean;
  /** It stands in what the agent said, so who asks and when is already there. */
  said?: boolean;
  primary?: boolean;
}) {
  const who = useWho();
  const { currency, id: workspace } = useWorkspace();
  const { keep: keepAnswered } = useDecisions();
  // Its failures are said on the card itself, where the answer was given.
  const keepResult = (result: Approval) => {
    if (result.id === given.id && result.workspace_id === workspace) keepAnswered(result);
  };
  const answer = useAction("approvals.answer", { quiet: true, onSuccess: keepResult });
  const confirmMail = useAction("tools.call", {
    quiet: true,
    onSuccess: (out) => keepResult(out as Approval),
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
  // A refusal may mean another window already answered. Read the decision,
  // even when its event or our acknowledgement never arrived.
  const recheck = owner === true && given.workspace_id === workspace && !!answer.error;
  const canRead = useHas("approvals.get") && owner === true && given.workspace_id === workspace;
  const live = useOp(
    "approvals.get",
    { id: given.id },
    { enabled: canRead && (answer.isSuccess || recheck) },
  );
  // Refused because it changed since it was opened: the engine sent the new version with the refusal.
  const since = privateReply(given) ? undefined : sinceSeen(answerError, given);
  const newest = [
    given,
    answer.data,
    canRead && !live.error ? live.data : undefined,
    since?.approval,
    confirmMail.data as Approval | undefined,
    mail,
  ].reduce<Approval>(latestDecision, given);
  // Reflect a missed decision or a deadline read in the waiting count and
  // batch choices too. Never collect unrelated history from a chat.
  useEffect(() => {
    if (!said && canRead && given.state !== newest.state && newest.state !== "pending") keepAnswered(newest);
  }, [said, canRead, given.state, newest, keepAnswered]);
  // A completion event can be lost while the first read still sees "approved".
  // Read back this decision only. Never replay the action or its approval.
  const awaiting = canRead && newest.state === "approved";
  const { refetch } = live;
  const submitting = useSubmitting(given.id, canRead && newest.state === "pending" && answer.isIdle, refetch);
  useEffect(() => {
    if (!awaiting) return;
    const timers = [1000, 4000, 15000].map((wait) =>
      setTimeout(() => void refetch({ cancelRefetch: false }), wait),
    );
    return () => timers.forEach(clearTimeout);
  }, [awaiting, newest.id, refetch, workspace]);
  // A phone's clock may be fast, or another screen may have renewed this
  // request. Use the deadline to schedule a read, never to invent an outcome.
  const a = newest;
  useEffect(() => {
    if (!canRead || a.workspace_id !== workspace || a.state !== "pending") return;
    const delay = Math.max(0, a.expires_at - Date.now() + 50);
    if (delay > 2_147_483_647) return;
    let timer = setTimeout(check, delay);
    let stopped = false;
    async function check() {
      const result = await refetch({ cancelRefetch: false });
      if (!stopped && (result.error || result.data?.state === "pending")) timer = setTimeout(check, 30_000);
    }
    return () => {
      stopped = true;
      clearTimeout(timer);
    };
  }, [a.id, a.workspace_id, a.state, a.expires_at, workspace, canRead, refetch]);
  const profile = aboutProfile(a.tool);
  const picture = profile && hasProfilePicture(a);
  const savingPermission = a.tool === "permissions.save";
  const privateFile = privateReply(a);
  const unavailable = unavailableFile(a) || (privateFile && !a.facts.bound);
  const restrictedFile = privateFile || unavailable;
  const replyChange = a.tool === REPLY_CHANGE;
  const [compared, setCompared] = useState<string>();
  const fixed = replyChange || restrictedFile || savingPermission || fixedApprovalTools.has(a.tool);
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
  const canAnswer = useHas("approvals.answer") && owner === true && a.workspace_id === workspace;
  const canConfirmMail =
    owner === false &&
    mail?.state === "pending" &&
    mail.id === a.id &&
    mail.workspace_id === workspace &&
    a.workspace_id === workspace &&
    !!a.facts.bound &&
    mail.facts.bound === a.facts.bound;
  const [selectedMode, setMode] = useState<Mode>("ask");
  const mode = restrictedFile && selectedMode !== "no" ? "ask" : selectedMode;
  const [note, setNote] = useState("");
  const [draft, setInput] = useState<Record<string, unknown>>();
  const [editingBound, setEditingBound] = useState<string>();
  const [removed, setRemoved] = useState<readonly number[]>([]);
  const trimmed = useMemo(() => withoutActions(asRecord(a.input), removed), [a.input, removed]);
  const [remember, setRemember] = useState<{ scope: Remember; bound?: string | null }>({ scope: "no" });
  const [limit, setEach] = useState<Money | null>();
  const [day, setDay] = useState<Money | null>(null);
  const [month, setMonth] = useState<Money | null>(null);
  // Even a disabled preview puts its input in the query key. Keep private
  // bytes out of the editor, previews and the answer itself.
  const was = restrictedFile ? noEdit : asRecord(a.input);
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
      : restrictedFile ||
          savingPermission ||
          a.state !== "pending" ||
          (connected && (!editingBound || !message))
        ? was
        : (draft ?? was);
  const edited = isEdited(was, input);
  const { facts, looking, fresh, error: previewError, retry } = useEdited(a, input, edited);
  const mismatch =
    !restrictedFile &&
    editingBound &&
    (editingBound !== a.facts.bound ||
      (connected &&
        (choices
          ? edited && fresh && !sameBatchReview(a, removed, facts)
          : !message || (edited && fresh && !sameMessageReview(a, was, input, facts)))));
  const read = useRead(fresh && !mismatch ? facts.bound : a.facts.bound);
  const unread = !readYet(read) && t("Read the new version first.");
  const now = edited ? { ...a, facts, input } : a;
  const missing = useNotConnected(now);
  const incomplete = unavailable
    ? t("This file request is incomplete. Decline it and ask the agent again.")
    : (!edited || fresh) && incompleteMail(now);
  const each = limit === undefined ? (facts.amount ?? null) : limit;
  const back = () => setMode(edited || editingBound ? "edit" : "ask");
  const sending = useRef(false);
  useEffect(() => {
    if (answerError) sending.current = false;
  }, [answerError]);
  const reply = (approve: boolean, as: Remember = "no") => {
    if (
      !canAnswer ||
      a.state !== "pending" ||
      submitting.busy() ||
      sending.current ||
      answer.isPending ||
      (approve && blocked)
    )
      return;
    sending.current = true;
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
      {
        onError: async () => {
          if (!canRead) return;
          const current = await live.refetch();
          if (
            !current.error &&
            current.data &&
            current.data.state !== "pending" &&
            current.data.id === a.id &&
            current.data.workspace_id === workspace
          )
            keepAnswered(current.data);
        },
      },
    );
  };
  const always = (as: "same" | "tool") => {
    setRemember({ scope: as, bound: facts.bound });
    setMode("always");
  };

  const checking = a.effect === "spend" ? t("Working out the new price") : t("Checking your changes");
  const blocked =
    (picture && (!compared || compared !== a.facts.bound) && t("Check the proposed picture first.")) ||
    (replyChange && (!compared || compared !== a.facts.bound) && t("Check the proposed change first.")) ||
    (mismatch && (batch || !connected) && t("The request changed. Undo your changes and review it again.")) ||
    (mismatch && t("Check the message fields and account. Undo your changes if the request has changed.")) ||
    (fixed && !since && answer.error?.code === "conflict" && t("Ask the agent for a new proposal.")) ||
    incomplete ||
    (edited && fresh && !facts.bound && t("Check the edit before approving.")) ||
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
  const may = replyChange || connected || missing || blocked ? { tool: false } : alwaysFor(a, facts, person);
  const filesThisHour = isOrdinaryFileWrite(a) && !blocked && !edited && !answer.isPending;
  const undo = () => {
    setInput(undefined);
    setRemoved([]);
    setEditingBound(undefined);
    setMode("ask");
  };
  const edit = useRef<HTMLButtonElement>(null);
  const decline = useRef<HTMLButtonElement>(null);
  const editor = useRef<HTMLDivElement>(null);
  const previousMode = useRef(mode);
  useEffect(() => {
    if (mode === "edit" && previousMode.current !== mode)
      editor.current?.querySelector?.<HTMLElement>('input, textarea, [role="checkbox"]')?.focus();
    if (mode === "ask" && previousMode.current === "edit") edit.current?.focus();
    if (mode === "ask" && previousMode.current === "no") decline.current?.focus();
    previousMode.current = mode;
  }, [mode]);
  const menu: MenuItem[] = [
    { label: t("Decline with a reason"), onSelect: () => setMode("no") },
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
      hint: t("Review who this covers before you decide."),
      onSelect: () => always("same"),
    },
    may.tool && {
      label: team
        ? t("Always allow when {others} asks {name}", { others: team.others, name: team.lead })
        : person
          ? t("Always, to anyone")
          : t("Always"),
      hint:
        a.tool === "files.write"
          ? t("Review access to all files in this workspace.")
          : t("Review who this covers before you decide."),
      onSelect: () => always("tool"),
    },
  ];
  // A yes to something this wide should be a decision, not the obvious press.
  const wide = useWideAsk(a.tool, a.input);
  const actionKind = primary && !wide && a.tool !== "browser.pay" ? "primary" : "plain";
  const [inspect, setInspect] = useState(false);
  const details = useId();
  const history =
    said &&
    !all &&
    !restrictedFile &&
    profileVisible &&
    a.state !== "pending" &&
    (Object.keys(was).length > 0 || !!a.facts.shown?.length || !!a.facts.amount);
  const open = restrictedFile
    ? canAnswer && !unavailable && a.state === "pending"
    : profileVisible && (a.state === "pending" || all || (history && inspect));

  return (
    <article
      data-chat-approval={said ? a.id : undefined}
      tabIndex={said ? -1 : undefined}
      aria-label={heading(a, fresh ? facts.summary : null)}
      className={cx(
        "@container/approval min-w-0 rounded-lg border bg-surface wrap-anywhere [&_button]:max-w-full [&_button]:whitespace-normal! [&_button]:wrap-anywhere [&_button:not([role=checkbox])]:h-auto! [&_button:not([role=checkbox])]:min-h-8",
        history ? "px-3 py-2.5" : "p-4 narrow:p-3",
        a.state === "pending" ? "border-line-strong shadow-sm" : "border-line",
      )}
    >
      <Summary
        approval={now}
        title={edited && !fresh ? engine(a.title) : heading(a, fresh ? facts.summary : null)}
        receipt={evidence}
        requester={
          team
            ? t("{name}, for {others}", { name, others: team.others })
            : said && !native && !["files.write", "terminals.run"].includes(a.tool)
              ? undefined
              : name
        }
        checking={edited && !fresh}
        inChat={said}
        history={
          history && (
            <button
              type="button"
              aria-expanded={inspect}
              aria-controls={details}
              onClick={() => setInspect(!inspect)}
              className="rounded-sm text-sm underline underline-offset-2 hover:text-fg"
            >
              {inspect ? t("Hide details") : t("Request details")}
            </button>
          )
        }
      />
      {(!edited || fresh) && <Destination approval={now} changed={changedAddress(a.facts, was, input)} />}
      <div className="min-w-0 empty:hidden">
        <div ref={editor} id={details} className="mt-3 min-w-0 border-t border-line pt-3 empty:hidden">
          {open && !restrictedFile && !history && (!edited || fresh) && (
            <Place approval={now} changed={!!since} />
          )}
          {open && canAnswer && executor && a.state === "pending" && <ExecutorReview approval={a} />}
          {open && picture && canAnswer && a.state === "pending" && (
            <ProfilePictureReview key={a.facts.bound} approval={a} ready={setCompared} />
          )}
          {!open ? null : replyChange && a.state === "pending" ? (
            canAnswer && <ReplyChangeReview key={a.facts.bound} approval={a} ready={setCompared} />
          ) : history ? (
            <Payload approval={a} />
          ) : mode === "edit" && a.state === "pending" && batch ? (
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
          ) : mode === "edit" && a.state === "pending" ? (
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
              {mismatch ? (
                <p role="status">{blocked}</p>
              ) : edited && !fresh ? (
                looking && (
                  <p role="status" className="text-sm text-fg2">
                    {checking}
                  </p>
                )
              ) : (
                <>
                  {!!facts.shown?.length && <EmailReview approval={now} all />}
                  {!connected && <Rest approval={now} rest={unchanged(input)} />}
                </>
              )}
            </div>
          ) : (
            <Payload approval={now} all={all} />
          )}
        </div>
        {/* The engine's reason it asks: what the owner weighs the answer against. */}
        {a.state === "pending" &&
          a.because &&
          !(restrictedFile && a.because === "No standing permission covers this yet.") &&
          (!(batch || executor) || a.because !== "Changing what Chausar may do always needs you.") && (
            <p className="mt-3 text-sm wrap-anywhere text-mute">{engine(a.because)}</p>
          )}
        {mode === "always" && a.state === "pending" && remember.bound !== facts.bound && (
          <p role="status" className="mt-3 text-sm text-wait-strong">
            {t("The request changed. Go back and check the limits again.")}
          </p>
        )}
        {previewError ? (
          <ErrorNote error={previewError} onRetry={retry} className="mt-3" />
        ) : since && a.state === "pending" ? (
          <div className="mt-3 text-wait-strong" role="status">
            <p className="font-medium">
              {t("This has changed since you opened it. Read it again before you answer.")}
            </p>
            {!restrictedFile && (
              <ChangedList
                changes={since.changes}
                payment={
                  a.tool === "browser.pay" && since.approval.facts.bound === a.facts.bound
                    ? a.facts.shown
                    : undefined
                }
              />
            )}
          </div>
        ) : (
          answerError && a.state === "pending" && <ErrorNote error={answerError} className="mt-3" />
        )}
        {a.state === "pending" && incomplete && !missing && (!restrictedFile || canAnswer) && (
          <p role="status" className="mt-3 text-sm font-medium text-wait-strong">
            {incomplete}
          </p>
        )}
        {a.state !== "pending" ? (
          <>
            {awaiting && live.error ? (
              <ErrorNote error={live.error} onRetry={() => void refetch()} className="mt-2" />
            ) : (
              awaiting && (
                <Button
                  size="sm"
                  kind="ghost"
                  className="mt-2"
                  busy={live.isFetching}
                  onClick={() => void refetch({ cancelRefetch: false })}
                >
                  {t("Check the result")}
                </Button>
              )
            )}
            {profile && profileVisible && a.state === "done" && !open && (
              <RemainingProfileChanges approval={a} />
            )}
            {!native && a.state === "expired" && (
              <p className="mt-2 text-sm text-fg2">
                {t("This request expired. Ask for a new request if you still want this action.")}
              </p>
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
        ) : submitting.pending && !answer.isPending ? (
          <p role="status" className="mt-3 text-sm text-fg2">
            {t("Checking the decision")}
          </p>
        ) : canRead && ((recheck && live.isFetching) || live.error) ? (
          live.error ? (
            <ErrorNote error={live.error} onRetry={() => void live.refetch()} className="mt-3" />
          ) : (
            <p role="status" className="mt-3 text-sm text-fg2">
              {t("Checking the decision")}
            </p>
          )
        ) : canConfirmMail ? (
          <div className="mt-3.5">
            <Button
              kind={actionKind}
              busy={confirmMail.isPending}
              why={blocked}
              onClick={() => {
                if (sending.current || blocked) return;
                sending.current = true;
                confirmMail.mutate({ name: "approvals.confirm_mail", input: { id: a.id, seen: read.read } });
              }}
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
              className="min-w-0 flex-1 basis-52"
              value={note}
              onChange={(e) => setNote(e.target.value)}
              placeholder={t("Why not? (optional)")}
              aria-label={t("Reason for saying no")}
            />
            <Button type="submit" kind="danger" busy={answer.isPending}>
              {t("Say no")}
            </Button>
            <Button kind="ghost" disabled={answer.isPending} onClick={back}>
              {t("Back")}
            </Button>
          </form>
        ) : mode === "always" ? (
          <div className="mt-3.5 flex flex-col gap-3">
            <FutureAccess
              approval={now}
              scope={remember.scope}
              name={team ? [team.lead, team.others].join(", ") : name}
            />
            {a.effect === "spend" && (
              <div className="flex flex-wrap gap-3">
                <Field label={t("Each time")} className="w-40 max-w-full">
                  <MoneyInput value={each} currency={facts.amount?.currency ?? currency} onChange={setEach} />
                </Field>
                <Field label={t("In a day")} className="w-40 max-w-full">
                  <MoneyInput value={day} currency={facts.amount?.currency ?? currency} onChange={setDay} />
                </Field>
                <Field label={t("In a month")} className="w-40 max-w-full">
                  <MoneyInput
                    value={month}
                    currency={facts.amount?.currency ?? currency}
                    onChange={setMonth}
                  />
                </Field>
              </div>
            )}
            <div className="flex flex-wrap gap-2">
              <Button
                kind="plain"
                busy={answer.isPending}
                why={
                  blocked ||
                  ((remember.bound !== facts.bound || !(remember.scope === "same" ? may.same : may.tool)) &&
                    t("The request changed. Go back and check the limits again.")) ||
                  (a.effect === "spend" && !each && !day && !month && t("Set at least one limit."))
                }
                onClick={() => reply(true, remember.scope)}
              >
                {a.effect === "spend" ? yesLabel(now) : t("Approve and save rule")}
              </Button>
              <Button
                kind="ghost"
                disabled={answer.isPending}
                onClick={() => {
                  if (remember.bound !== facts.bound) {
                    setEach(undefined);
                    setDay(null);
                    setMonth(null);
                  }
                  back();
                }}
              >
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
              <Button kind={actionKind} onClick={() => openPanel("connector", missing.id)}>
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
          <div className="mt-3 flex flex-wrap items-center gap-2 border-t border-line pt-3">
            {a.tool === "terminals.run" && (
              <p className="basis-full text-sm text-fg2">
                {t(
                  "This starts the command once in the folder shown. It may keep running after you leave this chat.",
                )}
              </p>
            )}
            {a.tool === "files.write" && !restrictedFile && (
              <p className="basis-full text-sm text-fg2">
                {t("Your approval covers this file change once.")}
              </p>
            )}
            <Button
              className="min-h-9"
              aria-describedby={privateFile && open ? details : undefined}
              kind={actionKind}
              busy={answer.isPending}
              why={blocked}
              onClick={() => reply(true)}
            >
              {yesLabel(now)}
            </Button>
            {mode === "edit" ? (
              <Button disabled={answer.isPending} onClick={undo}>
                {t("Undo my changes")}
              </Button>
            ) : (
              !fixed &&
              canPreview &&
              a.workspace_id === workspace &&
              (choices || (connected ? message : canEdit(was))) && (
                <Button
                  ref={edit}
                  disabled={answer.isPending}
                  onClick={() => {
                    if (a.facts.bound) {
                      setEditingBound(a.facts.bound);
                      setInput(was);
                      setRemoved([]);
                    }
                    setMode("edit");
                  }}
                >
                  {choices ? t("Choose actions") : t("Edit first")}
                </Button>
              )
            )}
            <Button disabled={answer.isPending} onClick={() => reply(false)}>
              {profile ? t("Reject") : native ? t("Decline permission") : t("No")}
            </Button>

            {restrictedFile ? (
              <Button ref={decline} kind="ghost" disabled={answer.isPending} onClick={() => setMode("no")}>
                {t("Decline with a reason")}
              </Button>
            ) : (
              !answer.isPending && (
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
              )
            )}
          </div>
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
function sinceSeen(
  error: unknown,
  given: Approval,
): { approval: Approval; changes: ShownChange[] } | undefined {
  const e = asRecord(error);
  const data = asRecord(e.data);
  if (e.code !== "conflict" || data.changed !== "since_seen" || !data.approval) return undefined;
  const approval = data.approval as Approval;
  if (approval.id !== given.id || approval.workspace_id !== given.workspace_id) return;
  return { approval, changes: (data.changes as ShownChange[] | undefined) ?? [] };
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
