import { SCROLLS_AFTER, ShownList } from "@/features/approvals/shown";
import type { PostView, Shown } from "@/contracts";
import { useAction, useOp } from "@/engine";
import { t, tn } from "@/i18n";
import { Button, Dialog, ErrorNote, Waiting, full } from "@/kit";

/**
 * One yes for these posts, every one shown in full as the engine will show it. What is said yes to
 * is exactly what is on screen: the version of each post that was read goes back with the yes.
 */
export function Yes({ posts, onClose }: { posts: PostView[]; onClose: () => void }) {
  const ids = posts.map((p) => p.id);
  const read = useOp("social.to_read", { post_ids: ids });
  const approve = useAction("social.approve", { onSuccess: onClose });
  return (
    <Dialog
      open
      onOpenChange={(o) => !o && onClose()}
      title={tn(ids.length, "Say yes to this post", "Say yes to these posts")}
      about={t("They are posted at their times, exactly as shown. A change to a post takes back its yes.")}
      width="lg"
      actions={
        <>
          <Button onClick={onClose}>{t("Not now")}</Button>
          <Button
            kind="primary"
            busy={approve.isPending}
            why={read.data ? undefined : t("Read them first")}
            onClick={() => read.data && approve.mutate({ post_ids: ids, seen: read.data.seen })}
          >
            {tn(ids.length, "Say yes to this post", "Say yes to these posts")}
          </Button>
        </>
      }
    >
      {read.error ? (
        <ErrorNote error={read.error} onRetry={() => void read.refetch()} />
      ) : read.data ? (
        <Everything shown={read.data.shown} due={read.data.due} timezone={read.data.timezone} />
      ) : (
        <Waiting rows={4} />
      )}
    </Dialog>
  );
}

/**
 * Every line of the yes. A short list that still does not fit the window scrolls here, and can be
 * reached with the keyboard; a long one scrolls inside `ShownList`.
 */
export function Everything({ shown, due, timezone }: { shown: Shown[]; due: number[]; timezone?: string }) {
  // The time of each post, the way every screen of the app says a time, in the person's language.
  const dates = due.values();
  const lines = [];
  for (const line of shown) {
    const when = line.label.endsWith(": when") ? dates.next().value : undefined;
    lines.push(when === undefined ? line : { ...line, display: full(when, { timeZone: timezone }) });
  }
  if (lines.length > SCROLLS_AFTER) return <ShownList shown={lines} all />;
  return (
    <div
      className="max-h-[55vh] overflow-y-auto overscroll-contain pr-1"
      role="group"
      tabIndex={0}
      aria-label={t("Everything this covers, {n} lines", { n: lines.length })}
    >
      <ShownList shown={lines} all />
    </div>
  );
}
