import {
  ArrowUpRight,
  Users,
  Wallet,
  Search,
  Bug,
  Accessibility,
  CalendarCheck,
  Table2,
  BadgeCheck,
  Clapperboard,
  House,
  BriefcaseBusiness,
  type LucideIcon,
} from "lucide-react";
import { useEffect, useMemo, useRef, useState } from "react";
import { asError, useCall, useCurrentServer, useHas, useWorkspace } from "@/engine";
import { useDraftKey } from "@/features/chat/drafts";
import { t } from "@/i18n";
import { said } from "@/i18n/said";
import { Button, Checkbox, Dialog, ErrorNote, Status, Waiting, cx, store, useStore } from "@/kit";
import { Markdown } from "@/kit/markdown";
import { useCan, useOwner } from "@/shell/role";
import { go } from "@/shell/router";
import { ours } from "./catalog-hi";
import { prompt } from "./examples";
import { SetDraft } from "./set-draft";
import { type Detail, type Listing, parseSuggestion, sameSuggestion } from "./words";

type Group = {
  example: string;
  name: string;
  about: string;
  icon: LucideIcon;
  tint: string;
  skills: string[];
};
function groups(): Group[] {
  return [
    {
      name: t("Job applications"),
      about: t("Role fit, CV edits and interview practice"),
      icon: BriefcaseBusiness,
      tint: "bg-prod-tint text-prod",
      example: t(
        "Compare my CV with the job description, suggest one evidence-backed edit and ask me a practice question. Ask for any missing material first.",
      ),
      skills: ["role-fit", "resume-evidence", "interview-practice"],
    },
    {
      name: t("Creator partnerships"),
      about: t("Sponsor fit, usage rights and results"),
      icon: Clapperboard,
      tint: "bg-mkt-tint text-mkt",
      example: t(
        "Review the sponsor brief against my audience, flag rights to negotiate and draft a results report using only the figures I share.",
      ),
      skills: ["sponsor-fit", "campaign-rights", "creator-results"],
    },
    {
      name: t("Property marketing"),
      about: t("Listing checks, tour shots and viewings"),
      icon: House,
      tint: "bg-sales-tint text-sales",
      example: t(
        "Check this listing for unsupported claims, plan the tour shots and draft a viewing handoff for the sales team.",
      ),
      skills: ["listing-audit", "tour-shot-list", "viewing-handoff"],
    },
    {
      name: t("Client delivery"),
      about: t("Scope changes, acceptance and renewals"),
      icon: BadgeCheck,
      tint: "bg-money-tint text-money",
      example: t(
        "Compare the brief with what we delivered. Separate extra requests, list acceptance checks and draft a renewal note.",
      ),
      skills: ["scope-change", "delivery-acceptance", "renewal-brief"],
    },
    {
      name: t("Sales discovery"),
      about: t("Buyer research, calls and introductions"),
      icon: Users,
      tint: "bg-prod-tint text-prod",
      example: t(
        "Build a buyer brief from my call notes, identify unresolved concerns and draft a personal introduction. Do not send it.",
      ),
      skills: ["account-brief", "call-review", "outreach-draft"],
    },
    {
      name: t("Finance review"),
      about: t("Renewals, expenses and payment matching"),
      icon: Wallet,
      tint: "bg-money-tint text-money",
      example: t(
        "Review my statement and invoices. List renewals, flag possible duplicate charges and match incoming payments. Keep uncertain matches separate.",
      ),
      skills: ["recurring-costs", "spend-audit", "payment-match"],
    },
    {
      name: t("Research and decisions"),
      about: t("Sources, competitors and trade-offs"),
      icon: Search,
      tint: "bg-sales-tint text-sales",
      example: t(
        "Compare these offers against my priorities, cite the evidence for each difference and tell me what could change the decision.",
      ),
      skills: ["evidence-brief", "competitor-comparison", "decision-check"],
    },
    {
      name: t("Product quality"),
      about: t("Bug reports, changes and release notes"),
      icon: Bug,
      tint: "bg-mkt-tint text-mkt",
      example: t(
        "Turn this issue into a reproducible report, suggest checks for the proposed fix and draft release notes for confirmed changes only.",
      ),
      skills: ["bug-triage", "change-review", "release-notes"],
    },
    {
      name: t("Inclusive design"),
      about: t("Interfaces, access and image descriptions"),
      icon: Accessibility,
      tint: "bg-prod-tint text-prod",
      example: t(
        "Review this screen for one user goal. Suggest a clearer layout, keyboard checks and descriptions for meaningful images.",
      ),
      skills: ["interface-critique", "accessibility-review", "image-descriptions"],
    },
    {
      name: t("Team coordination"),
      about: t("Daily priorities, project plans and updates"),
      icon: CalendarCheck,
      tint: "bg-sales-tint text-sales",
      example: t(
        "Turn my notes into today’s priorities, a project plan with owners and a short update for the team. Leave unassigned work open.",
      ),
      skills: ["daily-brief", "project-plan", "internal-update"],
    },
    {
      name: t("Data quality"),
      about: t("Source checks, metrics and reports"),
      icon: Table2,
      tint: "bg-money-tint text-money",
      example: t(
        "Check this sheet for errors, define the key metric and test whether the report’s conclusion follows from the data.",
      ),
      skills: ["data-audit", "metric-definition", "report-review"],
    },
  ];
}

export function setNames() {
  return new Map(groups().flatMap((g) => g.skills.map((id) => [id, g.name] as const)));
}

export function SkillSets({ items }: { items: Listing[] }) {
  const [more, setMore] = useState(false);
  const [selected, setSelected] = useState<string>();
  const owner = useOwner();
  const can = useCan();
  const supported = useHas("market.suggest");
  const ws = useWorkspace();
  const server = useCurrentServer();
  if (!supported || !can("market.suggest") || !can("market.get")) return null;
  const installed = new Map(
    items
      .filter((x) => x.kind === "skill" && x.identity.kind === "built_in" && x.source.id === "chausar")
      .map((x) => [x.id, x.installed]),
  );
  const choices = groups().filter((g) => g.skills.every((id) => installed.has(id)));
  const group = choices.find((g) => g.skills[0] === selected);
  if (!choices.length) return null;
  return (
    <section className="mb-6" aria-label={t("Skill sets")}>
      <div className="mb-2 flex items-center justify-between">
        <h3 className="font-semibold">{t("Skill sets")}</h3>
        {choices.length > 4 && (
          <Button size="sm" kind="ghost" aria-expanded={more} onClick={() => setMore(!more)}>
            {more ? t("Show fewer sets") : t("Show all {n} sets", { n: choices.length })}
          </Button>
        )}
      </div>
      <div className="grid grid-cols-[repeat(auto-fit,minmax(min(100%,12rem),1fr))] gap-2 narrow:grid-cols-2">
        {(more ? choices : choices.slice(0, 4)).map(({ name, icon: Icon, tint, about, skills }) => {
          const count = skills.filter((id) => installed.get(id)).length;
          return (
            <button
              type="button"
              aria-haspopup="dialog"
              key={name}
              className="group flex min-w-0 flex-col rounded-xl border border-line bg-surface p-3 text-left hover:bg-wash"
              onClick={() => setSelected(skills[0])}
            >
              <span className="mb-2 flex w-full items-center justify-between gap-1">
                <span className={cx("grid size-8 shrink-0 place-items-center rounded-lg", tint)}>
                  <Icon size={18} aria-hidden />
                </span>
                <span className="text-xs text-mute">
                  {count
                    ? t("{n} of {total} installed", { n: count, total: skills.length })
                    : t("{n} skills", { n: skills.length })}
                </span>
                <ArrowUpRight size={15} aria-hidden className="text-mute group-hover:text-fg narrow:hidden" />
              </span>
              <span className="font-medium">{name}</span>
              <span className="mt-1 text-sm leading-5 text-fg2">{about}</span>
            </button>
          );
        })}
      </div>
      {group && (
        <Review
          key={JSON.stringify([server.id, ws.id, owner, selected])}
          group={group}
          allowed={!!owner && can("market.install")}
          close={() => setSelected(undefined)}
        />
      )}
    </section>
  );
}

type Row = {
  id: string;
  d?: Detail;
  link?: string;
  blocked?: string;
  error?: ReturnType<typeof asError>;
};
type Call = ReturnType<typeof useCall>;

// A set never approves a new tool, hidden dependency, new cost or a different publisher.
async function read(call: Call, id: string): Promise<Row> {
  try {
    const [d, s] = await Promise.all([
      call("market.get", { kind: "skill", id, source: "chausar" }),
      call("market.suggest", { kind: "skill", id }),
    ]);
    const pin = parseSuggestion(s.reference);
    if (
      !pin ||
      pin.id !== id ||
      pin.kind !== "skill" ||
      !sameSuggestion(pin, d) ||
      !d.skill_md ||
      d.version !== s.version
    )
      return {
        id,
        blocked: t("This exact package is unavailable. Check the marketplace for a current version."),
      };
    if (s.another_source_installed)
      return {
        id,
        d,
        blocked: t(
          "A different publisher’s copy is installed. Review it in Marketplace before changing versions.",
        ),
      };
    const link = s.reference;
    if (
      s.installed !== !!d.installed ||
      d.blocked.length ||
      d.findings.length ||
      d.values.length ||
      d.parts?.length ||
      d.needs.some((n) => n.kind !== "ai") ||
      d.cost !== "Free." ||
      [...d.powers, ...(d.total ?? [])].some((p) => p.effect !== "read" || p.tools?.length)
    )
      return { id, d, link, blocked: d.blocked.map(said).join(" ") || t("Review this skill separately.") };
    return { id, d, link };
  } catch (e) {
    return { id, error: asError(e) };
  }
}

function Review({ group, allowed, close }: { group: Group; allowed: boolean; close: () => void }) {
  const key = useDraftKey("market-set/" + group.skills[0]);
  return <Selection key={key} group={group} allowed={allowed} close={close} storageKey={key} />;
}

function Selection({
  group,
  allowed,
  close,
  storageKey,
}: {
  group: Group;
  allowed: boolean;
  close: () => void;
  storageKey: string;
}) {
  const call = useCall();
  const [rows, setRows] = useState<Row[]>([]);
  const [settings] = useState(() =>
    store<{ skip: string[] }>("chausar.market.selection." + storageKey, { skip: [] }),
  );
  const { skip } = useStore(settings);
  const [busy, setBusy] = useState<string>();
  const [reading, setReading] = useState(true);
  const active = useRef(false);
  const lock = useRef(false);
  const ids = group.skills.join(",");
  useEffect(() => {
    let current = true;
    active.current = true;
    void Promise.all(ids.split(",").map((id) => read(call, id))).then((list) => {
      if (current) {
        setRows(list);
        setReading(false);
      }
    });
    return () => {
      current = false;
      active.current = false;
    };
  }, [ids, call]);

  const canAdd = (r: Row) => allowed && !!r.link && !r.blocked && !r.d?.installed;
  const chosen = useMemo(() => rows.filter((r) => !skip.includes(r.id)), [rows, skip]);
  const selected = chosen.filter(canAdd);
  const installed = useMemo(
    () =>
      chosen.flatMap((r) =>
        r.d?.installed && r.link && !r.blocked && !r.error ? [{ d: r.d, link: r.link }] : [],
      ),
    [chosen],
  );
  const totalInstalled = rows.filter((r) => !!r.d?.installed).length;
  const failed = selected.some((r) => r.error);
  function replace(row: Row) {
    if (active.current) setRows((prev) => prev.map((r) => (r.id === row.id ? row : r)));
  }
  async function install() {
    if (lock.current) return;
    lock.current = true;
    try {
      for (const row of selected) {
        if (!active.current || !row.d?.content) break;
        const { id, d } = row;
        setBusy(id);
        try {
          const x = await call("market.install", {
            kind: "skill",
            id,
            source: "chausar",
            content: row.d.content,
            values: {},
          });
          replace({ ...row, d: { ...d, installed: x }, error: undefined });
        } catch (e) {
          if (!active.current) break;
          // A lost receipt can mean the installation actually finished. Never replay a write.
          const fresh = await read(call, id);
          const error = asError(e);
          if (!fresh.d) {
            replace({
              ...fresh,
              blocked: t("Installation could not be confirmed. Check Installed before trying again."),
            });
            break;
          }
          if (fresh.blocked || fresh.d.installed) replace(fresh);
          else if (row.link !== fresh.link)
            replace({ id, blocked: t("This package changed. Close it and review the new version.") });
          else if (error.code === "conflict" || error.code === "invalid_input") replace({ ...fresh, error });
          else {
            replace({
              ...fresh,
              blocked: t("Installation could not be confirmed. Check Installed before trying again."),
              error,
            });
            break;
          }
        }
      }
    } finally {
      lock.current = false;
      if (active.current) setBusy(undefined);
    }
  }
  const open = (link: string) => {
    close();
    const q = new URLSearchParams(window.location.search);
    q.delete("install");
    q.set("panel", "package:" + link);
    go(window.location.pathname + "?" + q);
  };
  return (
    <Dialog
      open
      title={group.name}
      about={t(
        "Choose skills from Chausar. They add instructions only. Agents with access to all skills can use them. Your AI provider’s usual charges apply when you ask.",
      )}
      width="lg"
      onOpenChange={(o) => {
        if (!o && !lock.current) close();
      }}
      actions={
        <>
          <span role="status" className="mr-auto text-sm text-fg2">
            {busy
              ? t("Installing {name}", {
                  name: ours(true, rows.find((r) => r.id === busy)?.d?.title ?? busy),
                })
              : totalInstalled
                ? t("{n} of {total} installed", { n: totalInstalled, total: rows.length })
                : null}
          </span>
          {allowed && selected.length > 0 ? (
            <Button kind="primary" busy={!!busy} onClick={() => void install()}>
              {failed
                ? t("Retry selected ({n})", { n: selected.length })
                : t("Install selected ({n})", { n: selected.length })}
            </Button>
          ) : (
            <Button onClick={close} disabled={!!busy}>
              {t("Done")}
            </Button>
          )}
        </>
      }
    >
      {reading ? (
        <Waiting />
      ) : (
        <div className="space-y-3">
          {!allowed && <p>{t("Only the owner can install this.")}</p>}
          {chosen.length > installed.length && (
            <p className="text-sm text-fg2">{t("Finish setup for the selected skills to start a task.")}</p>
          )}
          {!busy && chosen.length > 0 && installed.length === chosen.length && (
            <SetDraft
              key={chosen.map((r) => r.id).join("/")}
              setId={group.skills[0]!}
              partial={chosen.length !== group.skills.length}
              items={installed}
              example={
                chosen.length === group.skills.length
                  ? group.example
                  : installed
                      .map(({ d }) => prompt(d))
                      .filter(Boolean)
                      .join("\n\n")
              }
              open={open}
              close={close}
            />
          )}
          {rows.map((row) => {
            const { id, d, error, blocked, link } = row;
            const title = d ? ours(true, d.title) : id;
            const example = d && prompt(d);
            return (
              <section key={id} aria-label={title} className="rounded-xl border border-line p-3.5">
                <div className="flex flex-wrap items-center justify-between gap-2 font-medium">
                  {canAdd(row) || d?.installed || blocked || error ? (
                    <Checkbox
                      checked={!skip.includes(id)}
                      disabled={!!busy}
                      onChange={(on) =>
                        settings.set(({ skip }) => ({
                          skip: on ? skip.filter((x) => x !== id) : [...skip, id],
                        }))
                      }
                      label={title}
                    />
                  ) : (
                    title
                  )}
                  {d?.installed && link && (
                    <Status tone={d.installed.health.state === "working" ? "done" : "needs"}>
                      {d.installed.health.state === "working" ? t("Installed") : t("Needs setup")}
                    </Status>
                  )}
                </div>
                {d && <p className="my-1 text-sm text-fg2">{ours(true, d.summary)}</p>}
                {error && <ErrorNote error={error} />}
                {blocked && <p className="text-sm text-fg2">{blocked}</p>}
                {d && (
                  <details className="mt-2 text-sm">
                    <summary className="cursor-pointer text-accent-ink">
                      {t("Review instructions and example")}
                    </summary>
                    {example && <p className="mt-2 rounded-md bg-wash p-3">“{example}”</p>}
                    <SkillText d={d} />
                  </details>
                )}
                {link && (d?.installed || blocked) && (
                  <Button size="sm" className="mt-2" onClick={() => open(link)} disabled={!!busy}>
                    {allowed && d?.installed?.health.state === "working"
                      ? t("Open and try skill")
                      : t("Review package")}
                    <ArrowUpRight size={14} aria-hidden />
                  </Button>
                )}
              </section>
            );
          })}
        </div>
      )}
    </Dialog>
  );
}

export function SkillText({ d }: { d: Detail }) {
  return (
    <div className="mt-2">
      <p className="text-xs text-mute">
        {t("Built-in instructions")} · {t("Version {version}", { version: d.version })}
      </p>
      <Markdown className="mt-2 text-fg2" text={d.skill_md?.replace(/^---\n[\s\S]*?\n---\n+/, "") ?? ""} />
    </div>
  );
}
