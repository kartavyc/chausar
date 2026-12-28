import { Layers3, Plus } from "lucide-react";
import { useState } from "react";
import type { MarketDecision, MarketEdition, MarketSubmission, QueuedSubmission } from "@/contracts";
import { useAction, useOp, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { said } from "@/i18n/said";
import {
  Button,
  Checkbox,
  Dialog,
  ErrorNote,
  Field,
  Input,
  Load,
  Section,
  Select,
  Status,
  Textarea,
  Time,
  confirm,
} from "@/kit";
import { useCan, useOwner } from "@/shell/role";
import { AgentTemplateParts, useAgentTemplateParts, type TemplateSelection } from "./agent-template-parts";
import { TemplatePortrait, useTemplatePortrait } from "./template-portrait";
import { PreviewLinks } from "./public-preview";
import { Rows } from "./rows";
import { useOwnItems } from "./sources";
import { kindName } from "./words";

const topics = ["market", "playbooks", "agents", "skills", "workflows", "dashboards"];
const reasons = ["privacy", "permissions", "rights", "instructions"] as const;
function reason(code: MarketDecision) {
  return {
    privacy: t("Remove private information"),
    permissions: t("Reduce permissions"),
    rights: t("Confirm publishing rights"),
    instructions: t("Clarify the instructions"),
    approve: t("Approve and share"),
  }[code];
}
function audience() {
  return t(
    "Everyone on this Chausar service can read and install approved versions. Installed copies stay after withdrawal.",
  );
}

export function Sharing() {
  const can = useCan();
  const owner = useOwner();
  const ws = useWorkspace().id;
  const catalog = useOp("market.search", {}, { topics });
  return (
    <>
      <div className="mb-6 flex items-start gap-3 rounded-xl bg-wash p-4">
        <Layers3 size={20} aria-hidden className="mt-0.5 shrink-0 text-fg2" />
        <div>
          <h2 className="font-semibold">{t("Across workspaces")}</h2>
          <p className="mt-1 max-w-prose text-sm text-fg2">{audience()}</p>
        </div>
      </div>
      {owner && can("market.submissions") && <Submissions key={ws} />}
      <Load query={catalog}>
        {(data) => {
          const items = data.items.filter((x) => x.source.kind === "shared");
          return items.length ? (
            <Rows title={t("Available here")} items={items} />
          ) : (
            <p className="border-t border-line py-4 text-sm text-mute">
              {t("No shared versions are available yet.")}
            </p>
          );
        }}
      </Load>
    </>
  );
}

function ReviewQueue({
  items,
  onReview,
}: {
  items: QueuedSubmission[];
  onReview: (item: QueuedSubmission) => void;
}) {
  return (
    <Section title={t("Review queue")}>
      {items.length === 0 && <p className="text-sm text-fg2">{t("No versions are waiting for review.")}</p>}
      {items.map((item) => (
        <article
          key={item.submission.id}
          className="flex flex-wrap items-center gap-3 border-t border-line py-3"
        >
          <div className="min-w-44 flex-1 wrap-anywhere">
            <h3 className="font-semibold">
              {item.submission.title} · {item.submission.version}
            </h3>
            <p className="my-1 text-sm text-fg2" dir="auto">
              {item.submission.changes}
            </p>
            <p className="text-xs text-mute">
              {item.workspace_name} · {kindName(item.submission.kind)} ·{" "}
              <Time at={item.submission.created_at} />
            </p>
          </div>
          <Button size="sm" onClick={() => onReview(item)}>
            {t("Review version")}
          </Button>
        </article>
      ))}
    </Section>
  );
}

function Submissions() {
  const own = useOp("market.submissions", {}, { topics: ["workspaces"] });
  const can = useCan();
  const workspace = useWorkspace();
  const [adding, setAdding] = useState(false);
  const [review, setReview] = useState<{ item: QueuedSubmission; acceptsFeedback: boolean }>();
  const withdraw = useAction("market.withdraw", { onSuccess: () => void own.refetch() });
  return (
    <>
      <Load query={own} rows={1}>
        {(data) => {
          const queue =
            data.review_queue ??
            data.items
              .filter((item) => item.state === "pending")
              .map((submission) => ({ submission, workspace_name: workspace.name }));
          const row = (x: MarketSubmission) => {
            const pending = x.state === "pending";
            const published = x.state === "published";
            const active = pending || published;
            const label = {
              pending: t("Waiting for review"),
              published: t("Published"),
              declined: t("Changes requested"),
              withdrawn: t("Withdrawn"),
              superseded: t("Replaced"),
            }[x.state];
            return (
              <article key={x.id} className="flex flex-wrap items-center gap-3 border-t border-line py-3">
                <div className="min-w-44 flex-1 wrap-anywhere">
                  <div className="flex flex-wrap items-center gap-2">
                    <strong>{x.title}</strong>
                    <span className="nums text-sm text-fg2">{x.version}</span>
                    <Status tone={pending || x.state === "declined" ? "needs" : published ? "done" : "quiet"}>
                      {label}
                    </Status>
                  </div>
                  <p className="my-1 text-sm text-fg2" dir="auto">
                    {x.changes}
                  </p>
                  <p className="text-xs text-mute">
                    {kindName(x.kind)} · <Time at={x.updated_at} />
                  </p>
                  {x.state === "declined" && x.decision && (
                    <div className="mt-1 space-y-1 text-sm text-fg2">
                      <p>{reason(x.decision)}</p>
                      {x.feedback && (
                        <p className="whitespace-pre-wrap" dir="auto">
                          {x.feedback}
                        </p>
                      )}
                      <p>{t("Edit the original, then submit it again.")}</p>
                    </div>
                  )}
                  {pending && !data.can_review && (
                    <p className="mt-1 text-sm text-fg2">
                      {t("The administrator reviews this on the computer running Chausar.")}
                    </p>
                  )}
                </div>
                {active && can("market.withdraw") && (
                  <Button
                    kind="ghost"
                    size="sm"
                    busy={withdraw.isPending && withdraw.variables?.id === x.id}
                    onClick={async () => {
                      if (
                        await confirm({
                          title: t("Withdraw {title} {version}?", { title: x.title, version: x.version }),
                          about: published
                            ? t("No new installs. Existing copies will keep working.")
                            : t("This cancels the review."),
                          action: t("Withdraw"),
                        })
                      )
                        withdraw.mutate({ id: x.id, fingerprint: x.fingerprint });
                    }}
                  >
                    {t("Withdraw")}
                  </Button>
                )}
              </article>
            );
          };
          // Newest first. Keep a published edition visible while its replacement is under review.
          const current: MarketSubmission[] = [];
          const history: MarketSubmission[] = [];
          const seen = new Set<string>();
          for (const item of data.items) {
            if (
              item.state === "published" ||
              item.state === "pending" ||
              (item.state === "declined" && !seen.has(item.source))
            )
              current.push(item);
            else history.push(item);
            seen.add(item.source);
          }
          return (
            <>
              {data.can_review && !!data.preview_links?.length && (
                <PreviewLinks links={data.preview_links} refresh={() => void own.refetch()} />
              )}
              {data.can_review && can("market.review") && (
                <ReviewQueue
                  items={queue}
                  onReview={(item) => setReview({ item, acceptsFeedback: data.review_queue !== undefined })}
                />
              )}
              <Section
                title={t("From this workspace")}
                aside={
                  can("market.submit") && (
                    <Button icon={Plus} kind="primary" onClick={() => setAdding(true)}>
                      {t("New submission")}
                    </Button>
                  )
                }
              >
                {!current.length && (
                  <p className="mb-3 max-w-prose text-sm text-fg2">
                    {t(
                      "Choose a skill, agent, workflow, dashboard or installed playbook. Check the files before requesting review.",
                    )}
                  </p>
                )}
                {current.map(row)}
                {!!history.length && (
                  <details className="my-2">
                    <summary className="cursor-pointer text-sm text-fg2">
                      {t("Previous versions")} ({history.length})
                    </summary>
                    {history.map(row)}
                  </details>
                )}
              </Section>
            </>
          );
        }}
      </Load>
      {adding && (
        <SubmissionDialog
          close={() => {
            setAdding(false);
            void own.refetch();
          }}
        />
      )}
      {review && (
        <ReviewDialog
          {...review}
          close={() => {
            setReview(undefined);
            void own.refetch();
          }}
        />
      )}
    </>
  );
}

const kinds = ["skill", "agent", "workflow", "dashboard", "playbook"] as const;
type Kind = (typeof kinds)[number];
export function SubmissionDialog({ close, agent }: { close: () => void; agent?: string }) {
  const [kind, setKind] = useState<Kind>(agent ? "agent" : "skill");
  const [item, setItem] = useState<string | null>(agent ?? null);
  const [version, setVersion] = useState("1.0.0");
  const [changes, setChanges] = useState("");
  const [selection, setSelection] = useState<TemplateSelection>({});
  const { choices, query, agents } = useOwnItems(kind);
  const shareable = agents?.filter((a) => a.state === "active" && !a.hidden && !a.lead) ?? [];
  const agentChoices = shareable.map(({ id, name }) => ({ value: id, label: name }));
  const selectedAgent = kind === "agent" ? shareable.find((a) => a.id === item) : undefined;
  const options = useAgentTemplateParts(selectedAgent);
  const items = kind === "agent" ? agentChoices : choices;
  const preview = useAction("market.share_preview");
  const revision = selectedAgent?.portrait;
  const includePicture = !!revision && selection.portrait_revision === revision;
  const portrait = useTemplatePortrait(preview.data?.kind, preview.data?.files, includePicture);
  const submit = useAction("market.submit", {
    onSuccess: close,
  });
  const pending = preview.isPending || submit.isPending;
  const valid = item && items.some((c) => c.value === item) && changes.trim() && version.trim();
  function previewFiles() {
    if (!item || !valid) return;
    const skill_ids = options.skills.data
      ?.filter(({ id }) => selection.skill_ids?.includes(id))
      .map(({ id }) => id);
    const routine_ids = options.routines.data
      ?.filter(({ id }) => selection.routine_ids?.includes(id))
      .map(({ id }) => id);
    preview.mutate({
      kind,
      item,
      version: version.trim(),
      changes: changes.trim(),
      ...(includePicture ? { portrait_revision: revision } : {}),
      ...(selectedAgent && skill_ids?.length ? { skill_ids } : {}),
      ...(selectedAgent && routine_ids?.length ? { routine_ids } : {}),
    });
  }
  return (
    <Dialog
      open
      width="lg"
      onOpenChange={(o) => !o && !pending && close()}
      title={preview.data ? t("Check what will be shared") : t("New submission")}
      actions={
        preview.data ? (
          <>
            <Button disabled={pending} onClick={() => preview.reset()}>
              {t("Back")}
            </Button>
            <Button
              kind="primary"
              busy={pending}
              disabled={portrait === null}
              onClick={() =>
                preview.data &&
                preview.variables &&
                submit.mutate({ draft: preview.variables, fingerprint: preview.data.fingerprint })
              }
            >
              {t("Submit for review")}
            </Button>
          </>
        ) : (
          <Button kind="primary" busy={pending} disabled={!valid} onClick={previewFiles}>
            {t("Preview files")}
          </Button>
        )
      }
    >
      {preview.data ? (
        <Files edition={preview.data} portrait={portrait} />
      ) : (
        <fieldset className="grid gap-4" disabled={pending}>
          <p className="text-sm text-fg2">
            {t("An administrator on this service reviews each version before sharing it.")}
          </p>
          <Field label={t("Kind")}>
            <Select<Kind>
              value={kind}
              disabled={pending}
              onChange={(v) => {
                setKind(v);
                setItem(null);
                setSelection({});
              }}
              options={kinds.map((k) => ({ value: k, label: kindName(k) }))}
            />
          </Field>
          {query.error ? (
            <ErrorNote error={query.error} onRetry={() => void query.refetch()} />
          ) : (
            <Field
              label={t("Which")}
              hint={
                !query.isPending && !items.length ? t("There are none of this kind here yet.") : undefined
              }
            >
              <Select<string>
                value={item}
                disabled={!items.length || pending}
                onChange={(id) => {
                  setItem(id);
                  setSelection({});
                }}
                options={items}
              />
            </Field>
          )}
          {selectedAgent && (
            <AgentTemplateParts options={options} selection={selection} onChange={setSelection} />
          )}
          <Field label={t("Version")} hint={t("For an update, increase the number, for example to 1.0.1.")}>
            <Input maxLength={32} value={version} onChange={(e) => setVersion(e.target.value)} />
          </Field>
          <Field
            label={t("Release notes")}
            hint={t("Describe the use or changes. These notes will be public here.")}
          >
            <Textarea maxLength={280} rows={3} value={changes} onChange={(e) => setChanges(e.target.value)} />
          </Field>
        </fieldset>
      )}
    </Dialog>
  );
}

function Files({ edition, portrait }: { edition: MarketEdition; portrait: string | null | undefined }) {
  const files = Object.entries(edition.files);
  const [selected, select] = useState(files[0]?.[0]);
  return (
    <div className="space-y-3">
      <div className="wrap-anywhere">
        <h3 className="font-semibold">
          {edition.title} · {edition.version}
        </h3>
        <p className="text-sm text-fg2">{edition.changes}</p>
      </div>
      <TemplatePortrait src={portrait} />
      {!!edition.powers.length && (
        <div>
          <h4 className="text-sm font-medium">{t("Permissions")}</h4>
          <ul className="list-inside list-disc text-sm text-fg2">
            {edition.powers.map((p) => (
              <li key={p.effect}>
                {said(p.words)} {p.caution && said(p.caution)}
              </li>
            ))}
          </ul>
        </div>
      )}
      <Field label={t("Files ({count})", { count: files.length })}>
        <Select<string>
          value={selected}
          onChange={select}
          options={files.map(([name]) => ({ value: name, label: name }))}
        />
      </Field>
      <pre
        tabIndex={0}
        className="max-h-64 overflow-auto rounded-lg bg-wash p-3 text-xs wrap-anywhere whitespace-pre-wrap"
      >
        {selected && edition.files[selected]}
      </pre>
      <p className="text-sm text-fg2">{audience()}</p>
    </div>
  );
}

function ReviewDialog({
  item,
  acceptsFeedback,
  close,
}: {
  item: QueuedSubmission;
  acceptsFeedback: boolean;
  close: () => void;
}) {
  const { submission, workspace_name } = item;
  const revision = { id: submission.id, fingerprint: submission.fingerprint };
  const files = useOp("market.review_files", revision, { topics: ["market"] });
  const portrait = useTemplatePortrait(files.data?.kind, files.data?.files);
  const [code, setCode] = useState<MarketDecision | null>(null);
  const [checked, check] = useState(false);
  const [feedback, setFeedback] = useState("");
  const decide = useAction("market.review", {
    onSuccess: close,
  });
  return (
    <Dialog
      open
      width="lg"
      onOpenChange={(o) => !o && !decide.isPending && close()}
      title={t("Review version")}
      actions={
        files.data &&
        !files.error && (
          <Button
            kind="primary"
            busy={decide.isPending}
            disabled={
              !code ||
              (code === "approve" ? !checked || portrait === null : acceptsFeedback && !feedback.trim())
            }
            onClick={() => {
              if (!code) return;
              const decision = {
                revision,
                decision: code,
                feedback: code !== "approve" && acceptsFeedback ? feedback.trim() : undefined,
              };
              decide.mutate(decision);
            }}
          >
            {code === "approve"
              ? t("Approve and share")
              : code
                ? t("Request changes")
                : t("Confirm decision")}
          </Button>
        )
      }
    >
      <Load query={files}>
        {(data) => (
          <>
            <div className="mb-3 space-y-1 rounded-lg bg-wash p-3 text-sm text-fg2">
              <p className="wrap-anywhere">{t("Submitted by {workspace}", { workspace: workspace_name })}</p>
              <p className="wrap-anywhere">
                {t("File fingerprint")} <code>{data.fingerprint}</code>
              </p>
            </div>
            <Files edition={data} portrait={portrait} />
            <fieldset disabled={decide.isPending} className="mt-4 grid gap-3 border-t border-line pt-4">
              <Field label={t("Decision")}>
                <Select<MarketDecision>
                  value={code}
                  disabled={decide.isPending}
                  onChange={(v) => {
                    setCode(v);
                    check(false);
                  }}
                  options={[
                    { value: "approve", label: t("Approve and share") },
                    ...reasons.map((value) => ({
                      value,
                      label: t("Request changes · {reason}", { reason: reason(value) }),
                    })),
                  ]}
                />
              </Field>
              {code === "approve" ? (
                <Checkbox
                  checked={checked}
                  onChange={check}
                  label={t("I checked the files, permissions and rights to share this version.")}
                />
              ) : (
                code &&
                acceptsFeedback && (
                  <Field
                    label={t("Reason for changes")}
                    hint={t("Only the submitting workspace can see this feedback in its history.")}
                  >
                    <Textarea
                      maxLength={500}
                      value={feedback}
                      onChange={(e) => setFeedback(e.target.value)}
                    />
                  </Field>
                )
              )}
            </fieldset>
          </>
        )}
      </Load>
    </Dialog>
  );
}
