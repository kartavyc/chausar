import type { Tab } from "@/contracts";
import { useAction, useOp, useSignal, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { Button, Select } from "@/kit";
import { useMay } from "@/shell/role";

/** What the site of a tab is for, where that matters: whose account may be open there. */
export function SiteLine({ tab }: { tab: Tab }) {
  const may = useMay("browser.site_use");
  const say = useAction("browser.site_use");
  const site = tab.site;
  if (!site || (tab.standing !== "money" && tab.standing !== "work")) return null;
  const work = tab.standing === "work";
  return (
    <div className="flex flex-wrap items-center gap-x-3 gap-y-1 border-b border-line px-3 py-1.5 text-sm text-fg2">
      <span className="min-w-0 flex-1">
        {work
          ? t(
              "Agents can send things here without asking. Chausar asks before a button that speaks of paying, but it cannot catch everything. Do not choose this for a shop or a bank.",
            )
          : t("You may be signed in to {site}, so agents only look. They ask before anything is sent.", {
              site,
            })}
      </span>
      {may && (
        <Button
          size="sm"
          kind="ghost"
          busy={say.isPending}
          onClick={() => say.mutate({ profile: tab.profile_id, site, use: work ? "money" : "work" })}
        >
          {work ? t("Only let them look") : t("Let them work here")}
        </Button>
      )}
    </div>
  );
}

/** Every site of a profile that says something, and what it is for. */
export function Sites({ profile }: { profile: string }) {
  const may = useMay("browser.site_use");
  const sites = useOp("browser.sites", { profile }, { topics: ["browser_profiles"] });
  const say = useAction("browser.site_use");
  const all = sites.data ?? [];
  if (all.length === 0) return null;
  const everywhere = all.some((s) => s.site === "*");
  return (
    <section className="flex flex-col gap-2">
      <h3 className="font-medium">{t("What agents may do on sites")}</h3>
      <p className="text-sm text-fg2">
        {everywhere
          ? t(
              "You may be signed in anywhere in this profile, so agents only look unless you say a site is for work.",
            )
          : t("Where you may be signed in, agents only look unless you say the site is for work.")}
      </p>
      {all
        .filter((s) => s.site !== "*")
        .map((s) => (
          <div key={s.site} className="flex items-center gap-3">
            <span className="min-w-0 flex-1 truncate">{s.site}</span>
            <div className="w-36 shrink-0">
              <Select
                label={t("What agents may do on {site}", { site: s.site })}
                value={s.standing === "work" ? "work" : "money"}
                disabled={!may}
                onChange={(use) => say.mutate({ profile, site: s.site, use })}
                options={[
                  { value: "money", label: t("Only look") },
                  { value: "work", label: t("Work") },
                ]}
              />
            </div>
          </div>
        ))}
    </section>
  );
}

/** What the browser held back of an agent's, with the owner's two answers. */
export function Held({ profile, site }: { profile: string; site?: string | null }) {
  const may = useMay("browser.held_answer");
  const held = useOp("browser.held", { profile }, { topics: ["browser_held"] });
  const answer = useAction("browser.held_answer");
  const all = (held.data ?? []).filter((h) => h.state === "held" && (!site || h.site === site));
  if (all.length === 0) return null;
  return (
    <div className="flex flex-col gap-1 border-b border-line bg-inner px-3 py-2 text-sm">
      <span className="font-medium">{t("An agent started this, and Chausar held it")}</span>
      {all.map((h) => (
        <div key={h.id} className="flex flex-wrap items-center gap-x-3 gap-y-1">
          <span className="min-w-0 flex-1 text-fg2">
            {h.press
              ? t("{what}, after {press}", { what: h.what, press: h.press })
              : t("{what}, sent by the page itself", { what: h.what })}
          </span>
          {may && (
            <>
              <Button size="sm" onClick={() => answer.mutate({ id: h.id, answer: "let_go" })}>
                {t("Let it go")}
              </Button>
              <Button size="sm" kind="ghost" onClick={() => answer.mutate({ id: h.id, answer: "drop" })}>
                {t("Drop it")}
              </Button>
            </>
          )}
        </div>
      ))}
    </div>
  );
}

/** What an agent changed on the page, shown when the owner takes the tab: until they say it is right,
 * what the tab sends is still held as the agent's. */
export function AgentChanged({ tab }: { tab: string }) {
  const may = useMay("browser.changes_seen");
  const changes = useOp("browser.agent_changes", { tab }, { topics: ["browser_tabs"] });
  const workspace = useWorkspace().id;
  useSignal(tab, (s) => {
    if (s.workspace_id === workspace && s.kind === "control") void changes.refetch();
  });
  const seen = useAction("browser.changes_seen");
  const c = changes.data;
  if (!c?.waits || c.changes.length === 0) return null;
  const line = (x: { label: string; state: string; value?: string | null }) => {
    if (x.state === "ticked") return t("{label}: ticked", { label: x.label });
    if (x.state === "not_ticked") return t("{label}: not ticked", { label: x.label });
    if (x.state === "moved") return t("{label}: moved", { label: x.label });
    if (x.value) return t("{label}: {value}", { label: x.label, value: x.value });
    return t("{label}: typed in", { label: x.label });
  };
  return (
    <div className="flex flex-col gap-1 border-b border-line bg-inner px-3 py-2 text-sm">
      <span className="font-medium">
        {t("An agent changed this page. Until you say it is right, what the page sends is held.")}
      </span>
      <ul className="flex flex-col gap-0.5 text-fg2">
        {c.changes.map((x) => (
          <li key={x.label}>{line(x)}</li>
        ))}
        {c.more > 0 && <li>{t("and {n} more", { n: c.more })}</li>}
      </ul>
      {may && (
        <div>
          <Button size="sm" onClick={() => seen.mutate({ tab }, { onSuccess: () => changes.refetch() })}>
            {t("That is right")}
          </Button>
        </div>
      )}
    </div>
  );
}
