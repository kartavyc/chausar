import { useEffect, useState } from "react";
import type { Approval, InboxLibrary, ReplyChange } from "@/contracts";
import { useCall, useEvents } from "@/engine";
import { t } from "@/i18n";
import { ShownList } from "./shown";

export const REPLY_CHANGE = "inbox.propose_reply_change";

// The previous wording stays in this mounted owner review. Never merge it into
// the shared approval, a query cache, or the answer sent back to the agent.
function compare(a: Approval, library: InboxLibrary) {
  if (library.revision !== a.facts.content || library.account !== a.facts.account) return;
  const read = (label: string) => a.facts.shown?.find((s) => !s.written && s.label === label)?.text;
  const title = read("Reply title");
  const reply = read("Proposed reply");
  const signature = read("Proposed signature");
  if (title && reply && !signature) {
    const old = library.replies.find((r) => r.title.toLowerCase() === title.toLowerCase());
    if (old ? old.title !== title || old.body === reply : library.replies.length >= 40) return;
    return { before: old?.body, label: "Proposed reply" };
  }
  if (signature && !reply && !title && library.signature !== signature)
    return { before: library.signature || undefined, label: "Proposed signature" };
}

export function ReplyChangeReview({
  approval: a,
  ready,
}: {
  approval: Approval;
  ready: (bound?: string) => void;
}) {
  const call = useCall();
  const input = a.input as Partial<ReplyChange> | null;
  const { thread_id, route } = input?.conversation ?? {};
  const [outdated, markOutdated] = useState(false);
  useEvents((event) => {
    if (
      event.workspace_id === a.workspace_id &&
      event.topic === "inbox" &&
      event.kind === "reply_library_changed" &&
      event.entity_id === input?.connection_id
    ) {
      // This decision covers only the wording the owner saw. A replacement
      // needs a new proposal, even if the previous comparison is in flight.
      markOutdated(true);
      ready(undefined);
    }
  });
  const [result, set] = useState<ReturnType<typeof compare> | null>(null);
  const bound = a.facts.bound;
  useEffect(() => {
    const ctl = new AbortController();
    if (!outdated && thread_id && route && bound) {
      call("inbox.reply_library", { thread_id, route }, ctl.signal).then(
        (library) => {
          if (ctl.signal.aborted) return;
          const change = compare(a, library);
          set(change);
          ready(change ? bound : undefined);
        },
        () => {
          if (!ctl.signal.aborted) set(undefined);
        },
      );
    }
    return () => {
      ctl.abort();
      ready(undefined);
    };
  }, [a, bound, call, outdated, ready, route, thread_id]);

  const shown = (a.facts.shown ?? []).map((s) =>
    !outdated && result?.label === s.label ? { ...s, before: result.before } : s,
  );
  return (
    <>
      <ShownList shown={shown} tool={a.tool} all />
      {(outdated || !result) && (
        <p role="status" className="mt-2 text-sm text-fg2">
          {!outdated && result === null && thread_id && route && bound
            ? t("Checking saved replies")
            : t("Check the saved replies in Inbox and ask for a new proposal.")}
        </p>
      )}
    </>
  );
}
