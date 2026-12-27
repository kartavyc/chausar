/** A native suggestion card, never extracted from arbitrary reply text. The assistant
 * supplies no labels, app URLs or actions. Only a still-matching package can be opened. */
import { ArrowRight, X } from "lucide-react";
import { useContext, useState } from "react";
import { useCurrentServer, useHas, useOp, useWorkspace } from "@/engine";
import { SkillTarget, selectedSkill } from "@/features/chat/use-here";
import { draftStore, useDraftKey } from "@/features/chat/drafts";
import { hasSkill } from "@/features/agents/skill-access";
import type { Detail } from "./words";
import { t } from "@/i18n";
import { Button, IconButton, Status, Waiting, useStore } from "@/kit";
import { canOpen } from "@/shell/panel";
import { useCan } from "@/shell/role";
import { go } from "@/shell/router";
import { ours } from "./catalog-hi";
import { Example, Mark, matches } from "./examples";
import { healthTone, healthWord, kindName, parseSuggestion, sameSuggestion } from "./words";

function review(reference: string) {
  // A leftover dialog query must not bypass reading the chosen package.
  const q = new URLSearchParams(window.location.search);
  q.delete("install");
  q.set("panel", "package:" + reference);
  go(window.location.pathname + "?" + q);
}

export function Suggestion({ reference, message }: { reference: string; message: string }) {
  const can = useCan();
  const has = useHas("market.get");
  const me = useOp("people.me", {}).data;
  const ws = useWorkspace();
  const server = useCurrentServer();
  const pinned = parseSuggestion(reference);
  if (!me || !pinned || !has || !can("market.get") || !canOpen("package")) return null;
  const person = me.device_id ?? (me.role === "owner" ? "owner" : null);
  const key = JSON.stringify(["suggestion", server.id, ws.id, person, message, reference]);
  return <Offer key={key} storageKey={person ? key : null} pinned={pinned} reference={reference} />;
}

type Pinned = NonNullable<ReturnType<typeof parseSuggestion>>;
function Offer({
  storageKey,
  pinned,
  reference,
}: {
  storageKey: string | null;
  pinned: Pinned;
  reference: string;
}) {
  const [hidden, setHidden] = useState(() => {
    try {
      return !!storageKey && sessionStorage.getItem(storageKey) === "1";
    } catch {
      return false;
    }
  });
  function hide(on: boolean) {
    setHidden(on);
    try {
      if (!storageKey) return;
      if (on) sessionStorage.setItem(storageKey, "1");
      else sessionStorage.removeItem(storageKey);
    } catch {
      // Keeping it hidden in this view is still useful when storage is unavailable.
    }
  }
  const { kind, id, source } = pinned;
  const can = useCan();
  const q = useOp(
    "market.get",
    { kind, id, source },
    {
      enabled: !hidden,
      topics: ["market", "skills", "workflows", "dashboards", "mcp_servers", "connections", "agents"],
    },
  );
  if (hidden)
    return (
      <Button size="sm" kind="ghost" onClick={() => hide(false)}>
        {t("Show suggestion")}
      </Button>
    );
  const d = q.data;
  if (q.error || (d && !sameSuggestion(pinned, d)))
    return (
      <p className="my-2 text-sm text-mute">
        {t("This exact package is unavailable. Check the marketplace for a current version.")}
        {q.error && (
          <Button size="sm" kind="ghost" onClick={() => void q.refetch()}>
            {t("Try again")}
          </Button>
        )}
      </p>
    );
  if (!d) return <Waiting rows={1} />;
  const installed = d.installed;
  const title = ours(true, d.title);
  const blocked = d.blocked.length > 0;
  return (
    <section
      aria-label={t("Marketplace suggestion")}
      className="my-3 max-w-xl min-w-0 rounded-xl border border-line bg-surface p-3"
    >
      <div className="flex items-start gap-3">
        <Mark x={d} />
        <div className="min-w-0 flex-1">
          <p className="text-xs text-mute">
            {kindName(kind)} · {t("Comes with Chausar")}
          </p>
          <h4 className="text-base font-semibold break-words">{title}</h4>
        </div>
        <IconButton size="sm" icon={X} label={t("Hide suggestion")} onClick={() => hide(true)} />
      </div>
      <p className="my-2 text-sm text-fg2">{ours(true, d.summary)}</p>
      {!installed && !blocked && matches(d) && (
        <div className="mb-3 rounded-lg bg-wash p-2.5">
          <Example x={d} />
        </div>
      )}
      <div className="flex flex-wrap items-center gap-2">
        {installed ? (
          <Status tone={healthTone(installed.health)}>
            {t("Installed")} · {healthWord(installed.health)}
          </Status>
        ) : blocked ? (
          <Status tone="trouble">{t("Cannot install")}</Status>
        ) : !can("market.install") ? (
          <span className="text-xs text-mute">{t("Only the owner can install this.")}</span>
        ) : (
          <span className="text-xs text-mute">{t("Version {version}", { version: d.version })}</span>
        )}
        {installed &&
          kind === "skill" &&
          installed.version === d.version &&
          installed.health.state === "working" && <TryHere d={d} installation={installed.installation} />}
        <Button
          size="sm"
          kind={installed || blocked ? "plain" : "primary"}
          className="ml-auto"
          onClick={() => review(reference)}
        >
          {installed ? t("Open installed version") : t("Review package")}
          <ArrowRight aria-hidden size={14} />
        </Button>
      </div>
    </section>
  );
}

function TryHere({ d, installation }: { d: Detail; installation: string }) {
  const target = useContext(SkillTarget);
  const can = useCan();
  if (!target || !can("market.installation") || !can("skills.get") || !can("skills.list")) return null;
  return <Requested target={target} d={d} installation={installation} />;
}

function Requested({
  target,
  d,
  installation,
}: {
  target: NonNullable<React.ContextType<typeof SkillTarget>>;
  d: Detail;
  installation: string;
}) {
  const ws = useWorkspace();
  const source = draftStore(useDraftKey(target.area));
  const selected = useStore(source, (state) => state.skill);
  const tool = useStore(source, (state) => state.tool || state.tab);
  const query = useOp(
    "market.installation",
    { installation },
    { topics: ["market", "skills", "skill_versions"] },
  );
  const entry = query.data;
  const items = entry?.items.filter((x) => x.kind === "skill");
  const item = items?.length === 1 ? items[0] : undefined;
  const q = useOp(
    "skills.get",
    { id: item?.id ?? "" },
    { enabled: !!item, topics: ["skills", "skill_versions"] },
  );
  if (query.error || q.error || !entry || !item || !q.data) return null;
  const s = q.data;
  const a = target.agent;
  if (
    entry.id !== d.id ||
    entry.version !== d.version ||
    entry.installation !== installation ||
    entry.kind !== "skill" ||
    entry.health.state !== "working" ||
    s.workspace_id !== ws.id ||
    s.id !== item.id ||
    a.workspace_id !== ws.id ||
    a.state !== "active" ||
    a.hidden
  )
    return null;
  if (!s.current || item.version !== s.current.version)
    return (
      <span className="text-xs text-mute">
        {t("The installed skill has been edited. Review it before use.")}
      </span>
    );
  if (!hasSkill(a, s))
    return <span className="text-xs text-mute">{t("This agent cannot use that skill.")}</span>;
  if (tool)
    return <span className="text-xs text-mute">{t("Remove the tool already in your draft first.")}</span>;
  if (selected)
    return (
      <span className="text-xs text-mute">
        {selected.id === s.id && selected.revision === s.current.id && selected.agent === a.id
          ? t("In this draft")
          : t("Remove the skill already in your draft first.")}
      </span>
    );
  return (
    <Button
      kind="primary"
      size="sm"
      onClick={() => {
        source.set((prev) =>
          prev.skill || prev.tool || prev.tab ? prev : { ...prev, skill: selectedSkill(s, a) },
        );
        target.focus();
      }}
    >
      {t("Use in this chat")}
    </Button>
  );
}
