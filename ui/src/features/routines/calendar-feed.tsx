import { useState } from "react";
import {
  asError,
  type EngineError,
  type Output,
  useAction,
  useCall,
  useCurrentServer,
  useHasAll,
  useOp,
  useStatus,
  useWorkspace,
} from "@/engine";
import { t } from "@/i18n";
import { Button, CopyButton, Dialog, ErrorNote, Input, Load } from "@/kit";

export function CalendarFeed() {
  const { id } = useWorkspace();
  const server = useCurrentServer();
  const online = useStatus().state === "online";
  const supported = useHasAll([
    "routines.calendar_feed",
    "routines.change_calendar_feed",
    "routines.calendar_link",
  ]);
  const me = useOp("people.me", {}, { enabled: online && supported, topics: ["devices", "workspaces"] });
  if (!online || !supported || me.error || !me.data?.host_owner) return null;
  return <Subscription key={JSON.stringify([server.id, server.url, id])} />;
}

function Subscription() {
  const feed = useOp("routines.calendar_feed", {}, { topics: ["holds", "workspaces"] });
  if (feed.error) return <ErrorNote error={feed.error} onRetry={() => void feed.refetch()} />;
  return (
    <Load query={feed}>
      {(state) => <Controls key={state.revision} state={state} refresh={() => void feed.refetch()} />}
    </Load>
  );
}

function Controls({ state, refresh }: { state: Output<"routines.calendar_feed">; refresh: () => void }) {
  const { available, enabled, revision } = state;
  const workspace = useWorkspace();
  const change = useAction("routines.change_calendar_feed");
  const [review, setReview] = useState<"replace" | "revoke">();
  const [url, setUrl] = useState<string>();
  const [error, setError] = useState<EngineError>();
  const [busy, setBusy] = useState(false);
  const call = useCall();
  // A bearer URL lives only in the open dialog. The query and mutation
  // caches hold the public revision, never the URL.
  async function show() {
    setBusy(true);
    setError(undefined);
    try {
      setUrl((await call("routines.calendar_link", { revision })).url);
    } catch (e) {
      setError(asError(e));
      refresh();
    } finally {
      setBusy(false);
    }
  }
  const pending = busy || change.isPending;
  const save = (action: "create" | "replace" | "revoke") =>
    change.mutate({ action, revision }, { onSettled: refresh });
  const replace = review === "replace";
  const action = replace ? t("Replace link") : t("Turn off subscription");
  return (
    <section
      className="mt-5 space-y-2 border-t border-line pt-4 text-sm"
      aria-label={t("Calendar subscription")}
    >
      <h3 className="font-medium">{t("Calendar subscription")}</h3>
      <p className="max-w-xl text-fg2">
        {available
          ? t(
              "Anyone with this link on this computer can see routine names and times in {workspace} for the next 30 days. Keep Chausar running for updates.",
              { workspace: workspace.name },
            )
          : t("Open an active workspace on the local engine to use a calendar link.")}
      </p>
      <div className="flex flex-wrap gap-2">
        {!enabled && available && (
          <Button size="sm" busy={pending} onClick={() => save("create")}>
            {t("Create private link")}
          </Button>
        )}
        {enabled && available && (
          <>
            <Button size="sm" busy={busy} disabled={change.isPending} onClick={show}>
              {t("Show private link")}
            </Button>
            <Button size="sm" disabled={pending} onClick={() => setReview("replace")}>
              {t("Replace link")}
            </Button>
          </>
        )}
        {enabled && (
          <Button size="sm" kind="danger" disabled={pending} onClick={() => setReview("revoke")}>
            {t("Turn off subscription")}
          </Button>
        )}
      </div>
      {error && <ErrorNote error={error} onRetry={show} />}
      {available && url && (
        <Dialog
          open
          title={t("Private calendar link")}
          onOpenChange={() => setUrl(undefined)}
          about={t(
            "Paste this link into a calendar app on this computer. Cloud calendars cannot fetch it. Keep the link private.",
          )}
        >
          <div className="flex items-center gap-2">
            <Input
              aria-label={t("Private calendar link")}
              readOnly
              spellCheck={false}
              value={url}
              onFocus={(e) => e.currentTarget.select()}
            />
            <CopyButton label={t("Copy link")} text={url} />
          </div>
        </Dialog>
      )}
      {review && (
        <Dialog
          open
          title={replace ? t("Replace the calendar link?") : t("Turn off this subscription?")}
          onOpenChange={() => setReview(undefined)}
          actions={
            <>
              <Button onClick={() => setReview(undefined)}>{t("Cancel")}</Button>
              <Button
                kind="danger"
                onClick={() => {
                  setReview(undefined);
                  save(review);
                }}
              >
                {action}
              </Button>
            </>
          }
        >
          {replace
            ? t("The old link will stop working. Subscribe again with the new link.")
            : t("Calendars will stop receiving updates. Previously saved events may stay in your calendar.")}
        </Dialog>
      )}
    </section>
  );
}
