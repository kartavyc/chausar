import { useEffect, useState } from "react";
import type { Approval, InboxLibrary, ReplyChange } from "@/contracts";
import { useCall, useEvents } from "@/engine";
import { t } from "@/i18n";
import { ShownList } from "./shown";

export const REPLY_CHANGE = "inbox.propose_reply_change";

// Only proposed values pass through the kernel's display marking. Keep hidden
// characters in the existing text visible too, without interpreting any markup.
const visible = (text: string) =>
  text.replace(/[\p{Cc}\p{Cf}\p{Z}\p{Default_Ignorable_Code_Point}\u2800]/gu, (c) =>
    c === "\n" || c === " " ? c : `[U+${c.codePointAt(0)!.toString(16).toUpperCase().padStart(4, "0")}]`,
  );

// The previous wording stays in this mounted owner review. Never merge it into
// the shared approval, a query cache, or the answer sent back to the agent.
function compare(a: Approval, library: InboxLibrary) {
  if (library.revision !== a.facts.content || library.account !== a.facts.account) return;
  const read = (label: string) => a.facts.shown?.find((s) => !s.written && s.label === label)?.text;
  const title = read("Reply title");
  const reply = read("Proposed reply");
  const rename = read("New reply title");
  const remove = read("Reply to remove");
  const signature = read("Proposed signature");
  const input = a.input as Partial<ReplyChange> | null;
  const clear = input && "clear_signature" in input && input.clear_signature === true;
  if ([reply, rename, remove, signature, clear].filter(Boolean).length !== 1) return;
  if (signature || clear) {
    if (title || library.signature === (signature ?? "") || (clear && !read("After your yes"))) return;
    return { label: "Current signature", before: library.signature } as const;
  }
  const name = remove ?? title;
  if (!name || (remove && title)) return;
  const matches = library.replies.filter((r) => r.title.toLowerCase() === name.toLowerCase());
  const old = matches[0];
  if (matches.length > 1 || (old && old.title !== name)) return;
  if (reply ? old?.body === reply || (!old && library.replies.length >= 40) : !old) return;
  if (rename) {
    if (name === rename) return;
    if (library.replies.some((r) => r !== old && r.title.toLowerCase() === rename.toLowerCase()))
      return "collision";
  }
  return { label: "Current saved reply", before: old?.body } as const;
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
          ready(change && change !== "collision" ? bound : undefined);
        },
        () => {
          if (!ctl.signal.aborted) {
            set(undefined);
            ready(undefined);
          }
        },
      );
    }
    return () => {
      ctl.abort();
      ready(undefined);
    };
  }, [a, bound, call, outdated, ready, route, thread_id]);

  const comparison = !outdated && result && result !== "collision" ? result : undefined;
  return (
    <>
      {comparison?.before && (
        <dl className="mb-2 grid min-w-0 grid-cols-[minmax(0,28%)_minmax(0,1fr)] gap-x-3 @max-[19rem]/approval:grid-cols-1">
          <dt className="text-sm text-fg2">{t(comparison.label)}</dt>
          <dd className="min-w-0 whitespace-pre-wrap wrap-anywhere" dir="auto">
            {visible(comparison.before)}
          </dd>
        </dl>
      )}
      <ShownList shown={a.facts.shown ?? []} tool={a.tool} all />
      {!comparison && (
        <p role="status" className="mt-2 text-sm text-fg2">
          {!outdated && result === "collision"
            ? t("A saved reply already has that title. Ask for a different title.")
            : !outdated && result === null && thread_id && route && bound
              ? t("Checking saved replies")
              : t("Check the saved replies in Inbox and ask for a new proposal.")}
        </p>
      )}
    </>
  );
}
