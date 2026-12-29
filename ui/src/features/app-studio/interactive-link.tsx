import { useQuery } from "@tanstack/react-query";
import { useState } from "react";
import type { File } from "@/contracts";
import { type OpName, useCall, useCurrentServer, useHasAll, useOp, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { Button, Checkbox, Dialog, ErrorNote, Section, Waiting, confirm, full, toast } from "@/kit";
import { Credential } from "./credential";
import { type AppBlock, type AppBlueprint, parseAppBlueprint } from "./model";
import { appChangeError } from "./operations";
import { AppPreview } from "./preview";
import { type Source, sameFile } from "./sharing";

type Link = {
  app_id: string;
  generation: string;
  path: string | null;
  version: number;
  sha256: string;
  expires_at: number;
};
type Created = { path: string | null; passcode: string | null; expires_at: number };
type Review = {
  page: AppBlueprint;
  content: string;
  expires_at: number | null;
  generation?: string | null;
  previous_version?: number | null;
  added_controls?: string[];
};

function permission(block: AppBlock, page: AppBlueprint) {
  const field = (key?: string) =>
    page.blocks.find(
      (candidate) =>
        candidate.type !== "metric" &&
        candidate.type !== "note" &&
        candidate.type !== "action_button" &&
        candidate.stateKey === key,
    );
  const label = block.label ?? "";
  switch (block.type) {
    case "counter":
      return block.min != null && block.max != null
        ? t("Change the count in “{label}” from {min} to {max}", { label, min: block.min, max: block.max })
        : t("Change the count in “{label}”", { label });
    case "choice":
      return t("Choose an option in “{label}”", { label });
    case "toggle":
      return t("Turn “{label}” on or off", { label });
    case "checklist":
      return t("Check items in “{label}”", { label });
    case "text_input":
      return block.addToListKey
        ? t("Use “{label}” to add items to “{list}”", { label, list: field(block.addToListKey)?.label ?? "" })
        : t("Type in “{label}”", { label });
    case "action_button": {
      const control = field(block.stateKey);
      const target = control?.label ?? "";
      switch (block.action) {
        case "reset_state":
          return t("Use “{label}” to reset this copy", { label });
        case "clear_done":
          return t("Use “{label}” to remove completed items from “{target}”", { label, target });
        case "increment":
          return t("Use “{label}” to change “{target}” by {amount}", {
            label,
            target,
            amount: block.delta ?? 1,
          });
        case "set_state": {
          const value =
            control?.type === "choice"
              ? control.options.find((o) => o.value === block.value)?.label
              : typeof block.value === "boolean"
                ? block.value
                  ? t("Yes")
                  : t("No")
                : block.value;
          return t("Use “{label}” to set “{target}” to “{value}”", {
            label,
            target,
            value: String(value ?? ""),
          });
        }
      }
    }
    default:
      return label;
  }
}
const revision = ({ id, version }: File) => ({ id, version });
type Target = { slug: string; app: ReturnType<typeof revision>; metadata: ReturnType<typeof revision> };

type Links = {
  "app_studio.links": [Record<string, never>, Link[]];
  "app_studio.unpublish": [Pick<Link, "app_id" | "generation">, boolean];
  "app_studio.publish_preview": [Target, Review];
  "app_studio.publish": [{ source: Target; content: string; approved_controls?: string[] }, Created];
};

function useLinks() {
  const call = useCall() as unknown as <N extends keyof Links>(
    op: N,
    input: Links[N][0],
  ) => Promise<Links[N][1]>;
  const me = useOp("people.me", {}, { topics: ["devices", "workspaces"] });
  const supported = useHasAll([
    "app_studio.links",
    "app_studio.unpublish",
    "app_studio.publish_preview",
    "app_studio.publish",
  ] as unknown as OpName[]);
  const enabled = supported && !!me.data?.host_owner && !me.error;
  const ws = useWorkspace();
  const server = useCurrentServer();
  const query = useQuery({
    queryKey: ["app-studio", "links", server.id, ws.id],
    enabled,
    queryFn: () => call("app_studio.links", {}),
    meta: { topics: ["app_studio", "files", "account"] },
    refetchInterval: (q) =>
      q.state.data?.length ? Math.max(1000, q.state.data[0]!.expires_at - Date.now()) : false,
  });
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<ReturnType<typeof appChangeError>>();
  async function run(task: () => Promise<void>) {
    if (busy) return;
    setBusy(true);
    setError(undefined);
    try {
      await task();
    } catch (e) {
      setError(appChangeError(e));
    } finally {
      await query.refetch();
      setBusy(false);
    }
  }
  function revoke(link: Link) {
    return (
      <Button
        size="sm"
        disabled={busy}
        onClick={async () => {
          if (
            !(await confirm({
              title: t("Close this interactive link?"),
              about: t("New visits will be blocked. Copies already open or saved can still be used."),
              action: t("Close link"),
            }))
          )
            return;
          void run(async () => {
            await call("app_studio.unpublish", { app_id: link.app_id, generation: link.generation });
            toast(t("Interactive link closed"));
          });
        }}
      >
        {t("Close interactive link")}
      </Button>
    );
  }
  const notice =
    error || query.error ? (
      <ErrorNote
        error={error ?? appChangeError(query.error)}
        onRetry={() => {
          setError(undefined);
          void query.refetch();
        }}
      />
    ) : null;
  return { call, enabled, query, run, revoke, busy, notice, server };
}

/** Keep revocation reachable even if a damaged or deleted project will no longer open. */
export function ActiveLinks() {
  const { enabled, query, notice, revoke } = useLinks();
  if (!enabled || (!query.data?.length && !notice)) return null;
  return (
    <Section title={t("Interactive links")} className="mt-6">
      {notice}
      {query.data?.map((link) => (
        <div
          key={link.app_id}
          className="flex flex-wrap items-center justify-between gap-2 border-b border-line py-3 text-sm"
        >
          <div className="min-w-0 wrap-anywhere">
            <p>{link.path ?? t("Missing project")}</p>
            <p className="text-fg2">
              {t("Version {n}", { n: link.version })} ·{" "}
              {t("Access ends {date}", { date: full(link.expires_at) })}
            </p>
          </div>
          {revoke(link)}
        </div>
      ))}
    </Section>
  );
}

export function InteractiveLink({ app, metadata, blocked }: Source & { blocked: string | null }) {
  const { call, enabled, query, run, revoke, busy, notice, server } = useLinks();
  const current = useOp("files.get", { path: app.path });
  const meta = useOp("files.get", { path: metadata.path });
  const [review, setReview] = useState<Review & Source>();
  const [checked, setChecked] = useState(false);
  const [approved, setApproved] = useState<string[]>([]);
  const [result, setResult] = useState<Created>();
  if (!enabled) return null;
  const link = query.data?.find((row) => row.app_id === app.id);
  const ready =
    !blocked &&
    !!query.data &&
    !query.error &&
    !current.error &&
    !meta.error &&
    !!current.data &&
    !!meta.data &&
    sameFile(current.data, app) &&
    sameFile(meta.data, metadata);
  const currentReview =
    ready &&
    !!review &&
    sameFile(app, review.app) &&
    sameFile(metadata, review.metadata) &&
    (review.generation ?? null) === (link?.generation ?? null);
  const additions = review?.added_controls ?? [];
  const canShare = currentReview && checked && additions.every((id) => approved.includes(id));
  const source = { slug: app.path.split("/")[1]!, app: revision(app), metadata: revision(metadata) };
  function inspect() {
    void run(async () => {
      const data = await call("app_studio.publish_preview", source);
      const parsed = parseAppBlueprint(JSON.stringify(data.page));
      if (!parsed.ok) throw new Error(t("This app cannot be shared with controls."));
      setChecked(false);
      setApproved([]);
      // Keep the exact reviewed payload available for inspection, including all choice labels.
      setReview({ ...data, app, metadata });
    });
  }
  function publish() {
    if (!canShare || !review) return;
    void run(async () => {
      setReview(undefined);
      const created = await call("app_studio.publish", {
        source,
        content: review.content,
        ...(additions.length && { approved_controls: additions.filter((id) => approved.includes(id)) }),
      });
      if (created.path) setResult(created);
      else toast(t("Shared copy updated"));
    });
  }
  return (
    <div className="border-b border-line p-4 text-sm">
      <Section title={t("Share an interactive app")} className="mb-0">
        <p className="mb-3 text-fg2">
          {t(
            "Readers can try the controls. Changes stay in their tab. Saved text inputs, filtered-out items, files and chat stay private.",
          )}
        </p>
        {query.isPending && <Waiting rows={1} />}
        {link && (
          <div className="mb-3 space-y-2">
            <p role="status">
              {link.sha256 === current.data?.sha256
                ? t("The interactive link matches the saved app.")
                : t("The interactive link shows version {n}.", { n: link.version })}
            </p>
            <p>{t("Access ends {date}", { date: full(link.expires_at) })}</p>
            {revoke(link)}
          </div>
        )}
        {ready && (
          <Button disabled={busy} onClick={inspect}>
            {t("Review interactive version {n}", { n: app.version })}
          </Button>
        )}
        {notice}
      </Section>
      {review && (
        <Dialog
          open
          width="lg"
          title={review.expires_at ? t("Update the interactive link?") : t("Review an interactive app")}
          about={
            review.expires_at
              ? t("Readers need the same link and passcode. Access ends {date}.", {
                  date: full(review.expires_at),
                })
              : t("Link and passcode for 7 days")
          }
          onOpenChange={(open) => {
            if (!open) setReview(undefined);
          }}
          actions={
            <>
              <Button onClick={() => setReview(undefined)}>{t("Cancel")}</Button>
              <Button kind="primary" disabled={!canShare || busy} onClick={publish}>
                {review.expires_at ? t("Update interactive link") : t("Make interactive link")}
              </Button>
            </>
          }
        >
          <div className="space-y-3 text-sm">
            <p>
              {t(
                "Anyone with the link and passcode can use these controls and see all options. The app always opens at the starting values.",
              )}
            </p>
            <AppPreview blueprint={review.page} meta={{ runtime: "declarative" }} />
            <details>
              <summary className="cursor-pointer">{t("All data readers receive")}</summary>
              <pre className="max-h-48 overflow-auto whitespace-pre-wrap wrap-anywhere">
                {JSON.stringify(review.page, null, 2)}
              </pre>
            </details>
            {!!additions.length && (
              <fieldset className="space-y-2">
                <legend>
                  {t("New or changed controls since shared version {n}", { n: review.previous_version! })}
                </legend>
                <p className="text-fg2">
                  {t(
                    "Check each change to update the link. Cancel to keep the previous version. Changes stay in each reader’s tab.",
                  )}
                </p>
                {review.page.blocks
                  .filter((b) => additions.includes(b.id))
                  .map((block) => (
                    <Checkbox
                      key={block.id}
                      label={permission(block, review.page)}
                      checked={approved.includes(block.id)}
                      disabled={!currentReview || busy}
                      onChange={(allow) =>
                        setApproved((items) =>
                          allow ? [...items, block.id] : items.filter((id) => id !== block.id),
                        )
                      }
                    />
                  ))}
              </fieldset>
            )}
            {!currentReview && (
              <p role="alert">{t("The app or its link changed. Reload the project and review it again.")}</p>
            )}
            <Checkbox
              label={t("I reviewed this page for private information and want to share it.")}
              checked={checked}
              onChange={setChecked}
              disabled={!currentReview || busy}
            />
          </div>
        </Dialog>
      )}
      {result?.path && result.passcode && (
        <Dialog
          open
          title={t("Interactive link ready")}
          about={t("Copy both now. Send the passcode separately. You won’t see it again.")}
          onOpenChange={(open) => {
            if (!open) setResult(undefined);
          }}
          actions={<Button onClick={() => setResult(undefined)}>{t("Done")}</Button>}
        >
          <div className="space-y-3">
            <Credential label={t("Link")} action={t("Copy link")} value={server.url + result.path} />
            <Credential label={t("Passcode")} action={t("Copy passcode")} value={result.passcode} />
            <p>{t("Access ends {date}", { date: full(result.expires_at) })}</p>
            {["localhost", "127.0.0.1", "[::1]"].includes(new URL(server.url).hostname) && (
              <p>{t("This link works only on this computer.")}</p>
            )}
          </div>
        </Dialog>
      )}
    </div>
  );
}
