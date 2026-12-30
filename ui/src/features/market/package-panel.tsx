import { useState } from "react";
import { useDraftKey } from "@/features/chat/drafts";
import { NewKind } from "../records/schema";
import { ours } from "./catalog-hi";
import { useAction, useOp } from "@/engine";
import { t } from "@/i18n";
import { said } from "@/i18n/said";
import { Button, ErrorNote, Facts, List, Load, Row, Section, Status, confirm, toast } from "@/kit";
import type { PanelProps } from "@/shell/feature";
import { Panel, openPanel } from "@/shell/panel";
import { useCan, useMay } from "@/shell/role";
import { go, useQueryValue } from "@/shell/router";
import { effectWords } from "@/features/connections/words";
import { PreviewButton, ReviewFromPreview } from "./public-preview";
import { ReviewLinkedPlugin } from "./linked-plugin";
import { useRefreshCatalog } from "./updates";
import { AppSkillConflict } from "./app-companions";
import { PackageReview } from "./package-review";
import { Launch } from "./launch";
import { Assignment } from "./assignment";
import { SkillText } from "./skill-sets";
import { Example, Mark, matches } from "./examples";
import { ToolDownload } from "./tool-download";
import { ServicePreview } from "./gallery";
import { RemovePackage, type Removal } from "./remove-package";
import { InstallDialog, NextButton, Steps, hasStep } from "./install";
import { PlaybookDialog } from "./playbook";
import { PlaybookUpdate } from "./playbook-update";
import { around } from "./screen";
import { packageRef } from "./index";
import {
  type Detail,
  healthTone,
  healthWord,
  kindName,
  madeBy,
  parseRef,
  parseSuggestion,
  sameSuggestion,
} from "./words";

/** One package: what it is, who made it, what it may do worst first, what it needs, and what an update changes. */
export default function PackagePanel({ id }: PanelProps) {
  if (id.startsWith("preview/")) {
    return (
      <Panel title={t("Marketplace")}>
        <ReviewFromPreview id={id.slice(8)}>{(d) => <Page key={id} d={d} linked />}</ReviewFromPreview>
      </Panel>
    );
  }
  if (id.startsWith("plugin/")) {
    return (
      <Panel title={t("Marketplace")}>
        <ReviewLinkedPlugin id={id.slice(7)}>{(d) => <Page key={id} d={d} linked />}</ReviewLinkedPlugin>
      </Panel>
    );
  }
  return <CatalogPackage id={id} />;
}

function CatalogPackage({ id }: PanelProps) {
  const pinned = parseSuggestion(id);
  const review = /^review\/([a-f0-9]{64})\/((?:skill|mcp)\/[a-z0-9-]+@[a-zA-Z0-9_-]+)$/.exec(id);
  const ref = pinned ?? parseRef(review?.[2] ?? id);
  const page = useOp(
    "market.get",
    { kind: ref.kind, id: ref.id, source: ref.source ?? null },
    { topics: [...around, "object_types"] },
  );
  // A refused refresh can leave a previous success in the query cache.
  if (page.error)
    return (
      <Panel title={kindName(ref.kind)}>
        <ErrorNote error={page.error} onRetry={() => void page.refetch()} />
      </Panel>
    );
  return (
    <Panel title={kindName(ref.kind)}>
      <Load query={page} rows={6}>
        {(d) =>
          review &&
          (d.content !== review[1] ||
            d.kind !== ref.kind ||
            d.id !== ref.id ||
            d.source.id !== ref.source) ? (
            <div className="space-y-3">
              <p role="status">{t("This package changed. Close it and review the new version.")}</p>
              <Button onClick={() => openPanel("package", review[2]!)}>{t("Review current copy")}</Button>
            </div>
          ) : pinned && !sameSuggestion(pinned, d) ? (
            <p role="status">
              {t("This exact package is unavailable. Check the marketplace for a current version.")}
            </p>
          ) : pinned ? (
            <PinnedPage pinned={pinned} reference={id} d={d} />
          ) : (
            <Page d={d} linked={!!review} key={id} />
          )
        }
      </Load>
    </Panel>
  );
}

// A source may have been removed since installation. Check the actual installed copy,
// even when its publisher is no longer listed in marketplace search.
function PinnedPage({
  pinned,
  reference,
  d,
}: {
  pinned: NonNullable<ReturnType<typeof parseSuggestion>>;
  reference: string;
  d: Detail;
}) {
  const status = useOp("market.suggest", { kind: pinned.kind, id: pinned.id }, { topics: around });
  if (status.error) return <ErrorNote error={status.error} onRetry={() => void status.refetch()} />;
  return (
    <Load query={status} rows={3}>
      {(x) =>
        x.reference !== reference ? (
          <p role="status">
            {t("This exact package is unavailable. Check the marketplace for a current version.")}
          </p>
        ) : x.another_source_installed ? (
          <p role="status">
            {t(
              "A different publisher’s copy is installed. Review it in Marketplace before changing versions.",
            )}
          </p>
        ) : (
          <Page d={d} pinned />
        )
      }
    </Load>
  );
}

function Page({ d, pinned, linked }: { d: Detail; pinned?: boolean; linked?: boolean }) {
  const can = useCan();
  const installKey = useDraftKey(["install", d.kind, d.id, d.source.id].join("/"));
  const [removal, setRemoval] = useState<Removal>();
  const [making, make] = useState(false);
  const missingType = d.needs.some((n) => n.kind === "record_type" && !n.ready);
  const missingField = d.needs.find((n) => n.kind === "records" && !n.ready);
  // In the address, so the dialog stays open when the panel turns into a sheet on a narrow window.
  const [asked, setAsked] = useQueryValue("install");
  // A review link can never request an installation dialog through its query string.
  const [requested, request] = useState(false);
  const installing = linked ? requested : asked === "1";
  const setInstalling = (on: boolean) => (linked ? request(on) : setAsked(on ? "1" : null));
  const installed = d.installed;
  // Installation is exclusive by kind and id, but the catalogue deliberately
  // keeps a different publisher's copy separate. Never treat one as the other.
  const compare = !pinned && !installed && d.install_via === "market";
  const catalogue = useOp("market.installed", {}, { enabled: compare, topics: around });
  const other =
    compare &&
    catalogue.data?.items.find(
      (x) => x.installed && x.kind === d.kind && x.id === d.id && x.source.id !== d.source.id,
    );
  const allowed =
    d.install_via === "content"
      ? can("content.tool_install")
      : d.install_via === "connect"
        ? can("connections.start") && can("connectors.get")
        : d.install_via === "playbook"
          ? can("playbooks.install")
          : can("market.install") && (!compare || (!!catalogue.data && !other));
  return (
    <div className="flex flex-col gap-6">
      <div>
        <div className="flex items-center gap-3">
          {d.kind !== "playbook" && <Mark x={d} />}
          <h3 className="min-w-0 text-lg font-semibold text-balance [overflow-wrap:anywhere]">
            {ours(d.identity.kind === "built_in", d.title)}
          </h3>
        </div>
        <p className="mt-1 text-fg2">{ours(d.identity.kind === "built_in", d.summary)}</p>
        <p className="mt-2 text-sm text-mute">
          {[kindName(d.kind), d.version && t("Version {version}", { version: d.version }), madeBy(d)]
            .filter(Boolean)
            .join(" · ")}
        </p>
      </div>

      {d.source.kind === "installed" && (
        <p role="status" className="text-sm text-fg2">
          {t("Showing the installed copy. Its source is unavailable. You can still use or remove it.")}
        </p>
      )}
      <PackageReview d={d} links />
      {!linked && <PreviewButton key={d.content} d={d} />}
      {!installed && matches(d) && (
        <div className="space-y-2 rounded-xl bg-wash p-3">
          <p className="text-sm font-medium">
            {d.kind === "dashboard"
              ? t("Charts and reports")
              : d.kind === "workflow"
                ? t("How it runs")
                : t("Try asking")}
          </p>
          <Example x={d} />
        </div>
      )}
      {d.blocked.length > 0 && (
        <Section title={t("Why it cannot be installed")}>
          <ul className="flex flex-col gap-2">
            {d.blocked.map((b) => (
              <li key={b}>
                <Status tone="trouble" className="max-w-full whitespace-normal! wrap-anywhere">
                  {said(b)}
                </Status>
              </li>
            ))}
          </ul>
          <AppSkillConflict x={d} />
        </Section>
      )}

      {compare && catalogue.error && (
        <ErrorNote error={catalogue.error} onRetry={() => void catalogue.refetch()} />
      )}
      {other ? (
        <div className="space-y-3">
          <p className="text-fg2">
            {t("Already installed from {source}. Only one copy can be installed.", {
              source: other.source.title,
            })}
          </p>
          <Button
            onClick={() => {
              setInstalling(false);
              openPanel("package", packageRef(other));
            }}
          >
            {t("Open installed version")}
          </Button>
        </div>
      ) : installed && d.install_via === "playbook" ? (
        <>
          <Started d={d} />
          {d.update && <PlaybookUpdate detail={d} installation={installed.installation} version={d.update} />}
        </>
      ) : installed ? (
        <Mine d={d} installation={installed.installation} review={setRemoval} />
      ) : (
        d.blocked.length === 0 &&
        allowed && (
          <div className="flex flex-wrap gap-2">
            <InstallButton d={d} onInstall={() => setInstalling(true)} />
          </div>
        )
      )}

      {d.install_via === "playbook" && !installed && <ServicePreview d={d} />}
      {d.update_changes && <Update d={d} />}

      {d.skill_md && d.identity.kind === "built_in" && d.kind === "skill" && (
        <details className="text-sm">
          <summary className="cursor-pointer font-medium">{t("Built-in instructions")}</summary>
          <SkillText d={d} />
        </details>
      )}
      {d.description && d.description !== d.summary && (
        <p className="whitespace-pre-line text-fg2">{d.description.replace(/(?<!\n)\n(?!\n)/g, " ")}</p>
      )}

      {d.powers.length > 0 && (
        <Section title={t("What it may do, worst first")}>
          <List>
            {d.powers.map((p) => (
              <Row
                key={`${p.effect}-${p.words}`}
                title={<span className="font-normal">{said(p.words)}</span>}
                stack
                sub={[effectWords(p.effect), p.caution && said(p.caution), p.tools?.join(", ")]
                  .filter(Boolean)
                  .join(". ")}
              />
            ))}
          </List>
        </Section>
      )}

      {d.needs.length > 0 && (
        <Section title={t("What it needs")}>
          <List>
            {d.needs.map((n, i) => (
              <Row
                key={`${n.kind}-${n.id}-${i}`}
                title={<span className="font-normal">{n.title}</span>}
                stack
                sub={said(n.words)}
                meta={
                  n.ready ? (
                    <Status tone="done">{t("In place")}</Status>
                  ) : (
                    <Status tone="quiet">{t("Not yet")}</Status>
                  )
                }
              />
            ))}
          </List>
          {missingType && can("objects.type_save") && (
            <Button onClick={() => make(true)}>{t("Add a kind of record")}</Button>
          )}
          {missingField && can("objects.type_get") && (
            <Button onClick={() => go("/records?type=" + encodeURIComponent(missingField.id))}>
              {t("Open in Records")}
            </Button>
          )}
          {making && <NewKind close={() => make(false)} done={() => make(false)} />}
        </Section>
      )}

      <Facts
        rows={[
          [t("Cost"), said(d.cost)],
          [t("Made by"), `${d.publisher.name} (${d.publisher.id})`],
          [t("Key"), d.identity.kind === "signed" ? d.identity.fingerprint : null],
          [t("From"), d.source.title],
          [t("Licence"), d.licence],
          [
            t("Read more"),
            d.homepage ? (
              <a className="text-link" href={d.homepage} target="_blank" rel="noreferrer">
                {d.homepage}
              </a>
            ) : null,
          ],
          [t("If you remove it"), ours(true, d.stays)],
        ]}
      />

      {d.findings.filter((f) => !f.blocks).length > 0 && (
        <Section title={t("Worth knowing")}>
          <List>
            {d.findings
              .filter((f) => !f.blocks)
              .map((f) => (
                <Row
                  key={f.text}
                  title={<span className="font-normal">{said(f.text)}</span>}
                  stack
                  sub={f.file}
                />
              ))}
          </List>
        </Section>
      )}

      {d.changes.length > 0 && (
        <Section title={t("What changed")}>
          <Facts rows={d.changes.map((c) => [c.version, ours(d.identity.kind === "built_in", c.text)])} />
        </Section>
      )}

      {d.files.length > 0 && (
        <details className="text-sm">
          <summary className="cursor-pointer text-fg2">{t("Its files and their fingerprints")}</summary>
          <Facts
            rows={d.files.map((f) => [
              f.path,
              <code key={f.path} className="break-all text-xs text-mute">
                {f.sha256}
              </code>,
            ])}
          />
          {d.content && (
            <p className="mt-2 text-xs text-mute">
              {t("The whole package")}: <code className="break-all">{d.content}</code>
            </p>
          )}
        </details>
      )}

      {removal && can("market.remove") && can("market.installation") && (
        <RemovePackage review={removal} d={d} close={() => setRemoval(undefined)} />
      )}
      {installing && allowed && !d.blocked.length && d.install_via === "market" && (
        <InstallDialog key={installKey} d={d} onClose={() => setInstalling(false)} />
      )}
      {installing && allowed && !d.blocked.length && d.install_via === "playbook" && (
        <PlaybookDialog d={d} onClose={() => setInstalling(false)} />
      )}
    </div>
  );
}

/** A playbook started here already: where it stands, and the way in. */
function Started({ d }: { d: Detail }) {
  const inst = d.installed;
  if (!inst) return null;
  return (
    <div className="flex flex-col gap-3">
      <Status tone={healthTone(inst.health)}>{said(healthWord(inst.health))}</Status>
      <div className="flex flex-wrap gap-2">
        <Button kind="primary" onClick={() => go(`/market/business/${inst.installation}`)}>
          {t("Open your business")}
        </Button>
      </div>
    </div>
  );
}

function InstallButton({ d, onInstall }: { d: Detail; onInstall: () => void }) {
  const about = (d.about ?? {}) as { id?: string; name?: string };
  switch (d.install_via) {
    case "connect":
      return (
        <Button kind="primary" onClick={() => openPanel("connector", about.id ?? d.id)}>
          {t("Connect")}
        </Button>
      );
    case "content":
      return <ToolDownload d={d} />;
    case "playbook":
      return (
        <Button kind="primary" onClick={onInstall}>
          {t("Start this business")}
        </Button>
      );
    default:
      return (
        <Button kind="primary" onClick={onInstall}>
          {t("Install")}
        </Button>
      );
  }
}

/** An installed package from the marketplace: its health, the steps left, and what can be done with it. */
function Mine({
  d,
  installation,
  review,
}: {
  d: Detail;
  installation: string;
  review: (r: Removal) => void;
}) {
  const can = useCan();
  const health = d.installed?.health;
  const ours = d.install_via === "market";
  const view = useOp(
    "market.installation",
    { installation },
    { topics: around, enabled: ours && can("market.installation") },
  );
  const back = useAction("market.rollback", {
    onSuccess: (v) => toast(t("Back to version {version}", { version: v.version })),
  });
  const copy =
    ours && can("market.installation") && !view.error && view.data?.version === d.installed?.version
      ? view.data
      : undefined;
  const share = useAction("market.export", { onSuccess: (f) => save(f.filename, f.text) });
  return (
    <div className="flex flex-col gap-4">
      {health && (
        <div className="flex flex-wrap items-center gap-3">
          <Status tone={healthTone(health)}>{healthWord(health)}</Status>
          <span className="text-fg2">{said(health.words)}</span>
          {!["open", "publish"].includes(health.next?.action ?? "") && <Launch x={d} known={copy} />}
          {health.next && d.kind !== "connection" && !hasStep(copy, health.next) && (
            <NextButton next={health.next} />
          )}
        </div>
      )}
      {ours && view.error && <ErrorNote error={view.error} onRetry={() => void view.refetch()} />}
      {copy && <Assignment d={d} x={copy} />}
      {copy && <Steps x={copy} />}
      {copy && copy.notes.length > 0 && (
        <ul className="list-disc space-y-1 pl-5 text-sm text-fg2">
          {copy.notes.map((n) => (
            <li key={n}>{said(n)}</li>
          ))}
        </ul>
      )}
      {ours && (
        <div className="flex flex-wrap gap-2">
          {copy?.previous && can("market.rollback") && (
            <Button
              busy={back.isPending}
              onClick={async () => {
                if (
                  await confirm({
                    title: t("Go back to version {version}?", { version: copy?.previous ?? "" }),
                    about: t("What you changed yourself since is kept where it can be."),
                    action: t("Go back"),
                  })
                )
                  back.mutate({ installation });
              }}
            >
              {t("Go back to {version}", { version: copy.previous })}
            </Button>
          )}
          {can("market.export") && (
            <Button busy={share.isPending} onClick={() => share.mutate({ installation })}>
              {t("Share as a file")}
            </Button>
          )}
          {can("market.remove") && copy && (
            <Button
              kind="ghost"
              onClick={(event) =>
                review({
                  copy,
                  stays: d.stays,
                  source: d.source.id,
                  builtIn: d.identity.kind === "built_in",
                  opener: event.currentTarget,
                })
              }
            >
              {t("Remove")}
            </Button>
          )}
        </div>
      )}
    </div>
  );
}

/** What the newer version changes, what it adds that it may do, and the button to take it. */
function Update({ d }: { d: Detail }) {
  const u = d.update_changes;
  const refresh = useRefreshCatalog();
  const update = useAction("market.update", {
    onSuccess: (v) => {
      refresh();
      toast(t("Updated to {version}", { version: v.version }));
    },
  });
  const may = useMay("market.update");
  if (!u || !d.installed) return null;
  const installation = d.installed.installation;
  return (
    <Section title={t("Version {to} is ready", { to: u.to })}>
      {u.publisher_changed && (
        <p className="mb-3">
          <Status tone="trouble">
            {t("Someone else signed this version. It will not be installed over yours.")}
          </Status>
        </p>
      )}
      {u.changes.length > 0 && (
        <Facts rows={u.changes.map((c) => [c.version, ours(d.identity.kind === "built_in", c.text)])} />
      )}
      {u.new_powers.length > 0 && (
        <>
          <p className="mt-3 text-fg2">{t("It may also do these, which yours does not:")}</p>
          <List>
            {u.new_powers.map((p) => (
              <Row
                key={p.words}
                title={<span className="font-normal">{said(p.words)}</span>}
                sub={(p.tools ?? []).join(", ")}
                stack
              />
            ))}
          </List>
        </>
      )}
      {!u.publisher_changed && d.blocked.length === 0 && may && (
        <Button
          kind="primary"
          className="mt-3"
          busy={update.isPending}
          onClick={async () => {
            if (
              (u.new_powers.length || d.kind === "skill" || !!d.app_review?.skills.length) &&
              !(await confirm({
                title: t("Update {title} to {version}?", {
                  title: ours(d.identity.kind === "built_in", d.title),
                  version: u.to,
                }),
                about: [
                  d.kind === "skill"
                    ? t(
                        "This replaces the saved instructions. A draft stays a draft. Agents already using the skill will use the new version.",
                      )
                    : d.kind === "mcp"
                      ? t("Your account, tool choices and saved skills stay as they are.")
                      : "",
                  ...u.new_powers.map((p) => said(p.words)),
                ]
                  .filter(Boolean)
                  .join(" · "),
                action: t("Update to {version}", { version: u.to }),
              }))
            )
              return;
            update.mutate({ installation, content: u.content }, { onError: refresh });
          }}
        >
          {t("Update to {version}", { version: u.to })}
        </Button>
      )}
    </Section>
  );
}

/** Save text as a file the person chose to keep. */
export function save(filename: string, text: string) {
  const url = URL.createObjectURL(new Blob([text], { type: "application/json" }));
  const a = document.createElement("a");
  a.href = url;
  a.download = filename;
  a.click();
  URL.revokeObjectURL(url);
}
