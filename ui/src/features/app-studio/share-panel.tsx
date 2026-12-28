import { useQuery } from "@tanstack/react-query";
import { useState } from "react";
import type { Published } from "@/contracts";
import { useCall, useCurrentServer, useHasAll, useOp, useStatus, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { Button, Checkbox, Dialog, ErrorNote, Input, Section, Waiting, confirm, full, toast } from "@/kit";
import { go } from "@/shell/router";
import type { AppBlueprint } from "./model";
import { appChangeError } from "./operations";
import {
  type ShareReview,
  type Source,
  publishSnapshot,
  reviewSnapshot,
  sameFile,
  shareStatus,
  snapshot,
  stopSnapshot,
} from "./sharing";

type Props = Source & { blueprint: AppBlueprint; blocked: string | null; reload: () => Promise<void> };

export function SharePanel(props: Props) {
  const me = useOp("people.me", {}, { topics: ["devices", "workspaces"] });
  const online = useStatus().state === "online";
  const supported = useHasAll([
    "files.get",
    "dashboards.get",
    "dashboards.list",
    "dashboards.save",
    "dashboards.publish_preview",
    "dashboards.publish",
    "dashboards.update_link_preview",
    "dashboards.update_link",
    "dashboards.unpublish",
    "dashboards.versions",
    "activity.list",
  ]);
  const server = useCurrentServer();
  if (!online || me.error || !me.data?.host_owner || !supported) {
    return (
      <p className="p-4 text-sm text-fg2">
        {t("Open this project as the owner on the host computer with dashboard sharing available.")}
      </p>
    );
  }
  return <Sharing key={server.id + "/" + props.app.id + "/" + props.app.version} {...props} />;
}

function Sharing({ app, metadata, blueprint, blocked, reload }: Props) {
  const call = useCall();
  const ws = useWorkspace();
  const server = useCurrentServer();
  const local = ["localhost", "127.0.0.1", "[::1]"].includes(new URL(server.url).hostname);
  const current = useOp("files.get", { path: app.path });
  const state = useQuery({
    queryKey: ["app-studio", "sharing", ws.id, app.id],
    queryFn: () => shareStatus(call, app),
    meta: { topics: ["dashboards", "devices", "workspaces"] },
    refetchInterval: (query) => {
      const end = query.state.data?.board?.protected_until;
      return end ? Math.max(1000, end - Date.now()) : false;
    },
  });
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<ReturnType<typeof appChangeError>>();
  const [review, setReview] = useState<ShareReview>();
  const [checked, setChecked] = useState(false);
  // Keep one-time credentials out of queries, mutations, workspace files and preferences.
  const [result, setResult] = useState<Published | null>(null);
  const board = state.data?.board;
  const build = state.data?.build;
  const doc = blocked ? null : snapshot(app, blueprint, ws.name);
  const stale = !!current.error || !current.data || !sameFile(current.data, app);
  const ready = !!doc && !blocked && !stale && !state.error && state.data?.managed;
  const source = { app, metadata };

  async function run(task: () => Promise<void>) {
    if (busy) return;
    setBusy(true);
    setError(undefined);
    setChecked(false);
    try {
      await task();
    } catch (e) {
      setReview(undefined);
      setError(appChangeError(e));
    } finally {
      await state.refetch();
      setBusy(false);
    }
  }

  function publish() {
    if (!review || !ready || !checked) return;
    void run(async () => {
      const link = await publishSnapshot(call, source, review);
      setReview(undefined);
      if (link) setResult(link);
      else toast(t("Shared copy updated"));
    });
  }

  async function stop() {
    if (!board?.published || busy) return;
    if (
      !(await confirm({
        title: t("Stop sharing this app snapshot?"),
        about: t("All links to this dashboard will close. Readers may keep copies they already saved."),
        action: t("Stop sharing"),
      }))
    )
      return;
    void run(async () => {
      await stopSnapshot(call, board);
      toast(t("Sharing stopped"));
    });
  }

  const reach = local && <p className="text-sm text-fg2">{t("This link works only on this computer.")}</p>;
  return (
    <div className="flex flex-col gap-4 p-4 text-sm">
      <Section title={t("Share a read-only snapshot")} className="mb-0">
        <p className="mb-3 text-fg2">
          {t(
            "Save the app’s starting values to a separate dashboard in this workspace. Readers see the workspace name and a fixed page, without controls, files or chat.",
          )}
        </p>
        {state.error ? (
          <ErrorNote error={appChangeError(state.error)} onRetry={() => void state.refetch()} />
        ) : !state.data ? (
          <Waiting rows={2} />
        ) : !state.data.managed ? (
          <div className="space-y-2">
            <p>
              {t(
                "The snapshot dashboard changed or has more than one match. Manage its links in Dashboards.",
              )}
            </p>
            <Button onClick={() => go(board ? "/dashboards/" + encodeURIComponent(board.id) : "/dashboards")}>
              {t("Open dashboards")}
            </Button>
          </div>
        ) : (
          <div className="flex flex-col gap-3">
            {board?.published ? (
              <div className="space-y-2 rounded-md border border-line bg-surface p-3">
                <p role="status" className="font-medium">
                  {!build || !current.data || current.error
                    ? t("A link is active. Its app version could not be verified.")
                    : build.sha256 === current.data.sha256
                      ? t("The shared copy matches the saved app.")
                      : t("Readers still see version {n}. The saved app has changed.", { n: build.version })}
                </p>
                <p>
                  {t("Readers need the same link and passcode. Access ends {date}.", {
                    date: full(board.protected_until!),
                  })}
                </p>
                <Button size="sm" disabled={busy} onClick={() => void stop()}>
                  {t("Stop sharing")}
                </Button>
              </div>
            ) : (
              <p role="status">{t("No active snapshot link")}</p>
            )}
            {reach}
            {blocked ? (
              <p>{blocked}</p>
            ) : current.isPending ? (
              <Waiting rows={1} />
            ) : current.data?.draft || current.data?.withheld != null ? (
              <p role="alert">{t("This file is marked as a draft or withheld from sharing.")}</p>
            ) : stale ? (
              <Button onClick={() => void reload()}>{t("Reload latest")}</Button>
            ) : !doc ? (
              <p role="alert">
                {t(
                  "Check for secrets, links or markup. Use a finished app with at least one visible value and a short description.",
                )}
              </p>
            ) : (
              <div>
                <details className="mb-3 rounded-md border border-line p-3 wrap-anywhere">
                  <summary className="cursor-pointer font-medium">
                    {t("What the workspace dashboard will contain")}
                  </summary>
                  <p className="mt-2 font-medium">{doc.title}</p>
                  {doc.pages[0]?.title !== doc.title && <p>{doc.pages[0]?.title}</p>}
                  <dl>
                    {doc.pages[0]?.widgets?.map((w) => (
                      <div key={w.id} className="mt-2">
                        <dt className="text-fg2">{w.title}</dt>
                        <dd>{String(w.options?.text)}</dd>
                      </div>
                    ))}
                  </dl>
                </details>
                <Button
                  kind="primary"
                  busy={busy}
                  disabled={!ready}
                  onClick={() =>
                    void run(async () => {
                      setReview(await reviewSnapshot(call, source, doc, board ?? null));
                    })
                  }
                >
                  {t("Save and review version {n}", { n: app.version })}
                </Button>
                <p className="mt-2 text-fg2">
                  {t("Saving the dashboard won’t change what readers see until you confirm.")}
                </p>
              </div>
            )}
          </div>
        )}
        {error && <ErrorNote error={error} />}
      </Section>
      {review && (
        <Dialog
          open
          width="lg"
          onOpenChange={(open) => {
            if (!open && !busy) setReview(undefined);
          }}
          title={
            review.board.published ? t("Replace the copy at the same link?") : t("Share a read-only snapshot")
          }
          about={
            review.board.published
              ? t("Readers need the same link and passcode. Access ends {date}.", {
                  date: full(review.board.protected_until!),
                })
              : t("Link and passcode for 7 days")
          }
          actions={
            <>
              <Button disabled={busy} onClick={() => setReview(undefined)}>
                {t("Cancel")}
              </Button>
              <Button kind="primary" disabled={!checked || !ready} busy={busy} onClick={publish}>
                {review.board.published ? t("Update shared copy") : t("Make a link")}
              </Button>
            </>
          }
        >
          <div className="flex flex-col gap-3">
            {reach}
            <iframe
              title={t("The page as it will be shared")}
              sandbox=""
              srcDoc={review.html}
              className="h-80 w-full rounded-md border border-line bg-white narrow:h-56"
            />
            {!ready && (
              <p role="alert">{t("The app or its link changed. Reload the project and review it again.")}</p>
            )}
            <Checkbox
              label={t("I reviewed this page for private information and want to share it.")}
              checked={checked}
              onChange={setChecked}
              disabled={busy || !ready}
            />
          </div>
        </Dialog>
      )}
      {result && (
        <Dialog
          open
          title={t("Private link ready")}
          about={t("Copy both now. Send the passcode separately. You won’t see it again.")}
          onOpenChange={(open) => {
            if (!open) setResult(null);
          }}
          actions={<Button onClick={() => setResult(null)}>{t("Done")}</Button>}
        >
          <div className="flex flex-col gap-3">
            <Credential label={t("Link")} action={t("Copy link")} value={server.url + result.path} />
            {result.passcode && (
              <Credential label={t("Passcode")} action={t("Copy passcode")} value={result.passcode} />
            )}
            {result.expires_at && <p>{t("Access ends {date}", { date: full(result.expires_at) })}</p>}
            {reach}
          </div>
        </Dialog>
      )}
    </div>
  );
}

function Credential({ label, action, value }: { label: string; action: string; value: string }) {
  return (
    <div className="flex items-center gap-2">
      <Input
        readOnly
        aria-label={label}
        value={value}
        onFocus={(e) => e.currentTarget.select()}
        className="min-w-0 flex-1 font-mono"
      />
      <Button
        onClick={async () => {
          try {
            await navigator.clipboard.writeText(value);
            toast(t("{field} copied", { field: label }));
          } catch {
            toast(t("Select the text and copy it manually."));
          }
        }}
      >
        {action}
      </Button>
    </div>
  );
}
