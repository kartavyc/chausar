import { CircleQuestionMark, CircleSlash, Clock } from "lucide-react";
import { ChatOrigin } from "@/features/chat/decision-chat";
import type { ReactNode } from "react";
import type { Approval, Effect, Receipt } from "@/contracts";
import { useOp, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { type StateWords, Status, Time, money } from "@/kit";
import { clock, date } from "@/kit/format";
import { useCan } from "@/shell/role";
import { Link } from "@/shell/router";
import { makesMedia } from "../workflow-media/fields";
import { ApprovalCredits } from "../workflow-media/credits";
import { changedAfterYes } from "./again";
import { ownPermissionStanding } from "./own-permission";
import { asRecord, isPaidGeneration } from "./payload";
import { hasRemainingProfileChanges } from "./profile-review";
import { aboutProfile, aboutSideWork } from "./who";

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
export function standing(a: Approval, receipt: Receipt | undefined): Standing {
  const decision = ownPermissionStanding(a);
  if (decision) return decision;
  if (a.state === "done" && a.tool === "terminals.run") return ["quiet", "Command started"];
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
  if (
    a.state === "done" &&
    (a.tool === "content.generate_quote" ||
      (a.tool === "content.generate" &&
        asRecord(a.result).needs_confirmation === true &&
        !asRecord(a.result).generation))
  )
    return ["quiet", "Price checked. No order placed."];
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
// A routine may need a decision before anyone has opened its chat. Looking
// up the requesting run does not visit the conversation.
function RequestChat({ runId, agent, directChat }: { runId: string; agent: string; directChat: boolean }) {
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
    !run.conversation_id ||
    (!(directChat && run.kind === "chat") &&
      (run.kind !== "ask" ||
        run.actor.kind !== "workflow" ||
        run.actor.step !== "work" ||
        !run.actor.workflow_id.startsWith("rtn_")))
  )
    return null;
  return (
    <>
      {directChat && run.kind === "chat" && <RequestOrigin id={run.conversation_id} />}
      <Link
        className="text-sm text-link hover:underline"
        to={`/chat/${encodeURIComponent(run.conversation_id)}`}
      >
        {t("See the conversation")}
      </Link>
    </>
  );
}

function RequestOrigin({ id }: { id: string }) {
  const workspace = useWorkspace().id;
  const { data, error } = useOp("conversations.get", { id });
  if (error || data?.id !== id || data.workspace_id !== workspace || data.agent_access === "none")
    return null;
  return <ChatOrigin chat={data} />;
}

export function Summary({
  approval: a,
  title,
  requester,
  receipt,
  history,
  checking,
  inChat,
}: {
  approval: Approval;
  title: string;
  requester?: string;
  receipt?: Receipt;
  history?: ReactNode;
  checking?: boolean;
  inChat?: boolean;
}) {
  const workspace = useWorkspace().id;
  const [tone, words, icon] = standing(a, receipt);
  const can = useCan();
  const terminal = a.tool === "terminals.run" && a.state === "done" && asRecord(a.result).id;
  const pending = a.state === "pending";
  const workRequest = a.tool === "files.write" || a.tool === "terminals.run";
  const deadline = new Date(a.expires_at);
  const { amount } = a.facts;
  const price = amount && money(amount, { exact: true }) + " " + amount.currency;
  return (
    <header className="min-w-0 space-y-1.5">
      {inChat && pending && <ChatOrigin />}
      <div className="flex flex-wrap items-baseline justify-between gap-x-4 gap-y-1">
        <h3 className="min-w-0 flex-1 basis-52 text-base font-semibold wrap-anywhere">{title}</h3>
        {pending && !checking && price && (
          <p className="nums text-lg font-semibold">
            {makesMedia(a.tool) ? t("Estimated {amount}", { amount: price }) : price}
          </p>
        )}
      </div>
      {pending &&
        !checking &&
        a.workspace_id === workspace &&
        a.actor.kind === "workflow" &&
        isPaidGeneration(a) && <ApprovalCredits approval={a} />}
      {pending && !checking && a.effect === "spend" && !price && (
        <Status tone="needs" className="whitespace-normal!">
          {isPaidGeneration(a)
            ? t("The price is not known before it is made.")
            : t("Chausar cannot see the amount")}
        </Status>
      )}
      <div className="flex flex-wrap items-center gap-x-3 gap-y-1 text-sm text-fg2" aria-live="polite">
        {pending ? (
          <>
            <Status tone="needs" icon={Clock} className="whitespace-normal!">
              <span>
                {Number.isFinite(deadline.getTime()) ? (
                  <>
                    {t("Expires")}{" "}
                    <time dateTime={deadline.toISOString()}>
                      {date(a.expires_at)}, {clock(a.expires_at)}
                    </time>
                  </>
                ) : (
                  t("Your answer is needed")
                )}
              </span>
            </Status>
            {requester && (
              <>
                <span>{requester}</span>
                <Time at={a.created_at} />
              </>
            )}
          </>
        ) : (
          <>
            <Status tone={tone} icon={icon} className="whitespace-normal!">
              {t(words)}
            </Status>
            {!inChat && workRequest && requester && <span>{requester}</span>}
            <Time at={a.updated_at} />
            {typeof terminal === "string" &&
              /^term_[a-zA-Z0-9_-]+$/.test(terminal) &&
              a.workspace_id === workspace &&
              ["files.list", "files.preview", "files.write", "terminals.list", "terminals.get"].every(
                can,
              ) && (
                <Link className="text-link hover:underline" to={"/files?terminal=" + terminal}>
                  {t("Check command output")}
                </Link>
              )}
            {history}
          </>
        )}
        {!inChat &&
          a.workspace_id === workspace &&
          a.actor.kind === "agent" &&
          ((pending && requester) || workRequest) && (
            <RequestChat
              runId={a.actor.run_id}
              agent={a.actor.agent_id}
              directChat={aboutSideWork(a.tool) || workRequest}
            />
          )}
      </div>
    </header>
  );
}
