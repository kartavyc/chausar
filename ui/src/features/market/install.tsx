import { useRefreshCatalog } from "./updates";
import { useLayoutEffect, useRef, useState } from "react";
import { SkillWindow } from "@/features/agents/skills";
import { ours } from "./catalog-hi";
import { Assignment } from "./assignment";
import { portraitFile, TemplatePortrait, useTemplatePortrait } from "./template-portrait";
import { TemplateAppSetup } from "./template-app-setup";
import { PackageReview, PowerDetails } from "./package-review";
import { Launch } from "./launch";
import { prompt } from "./examples";
import { saveTemplateRoutine, templateSchedule } from "./template-routine";
import { useAgentAccess, useCan, useOwner } from "@/shell/role";
import { useAsleep } from "@/shell/asleep";
import { asError, useAction, useCall, useHasAll, useOp, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { said } from "@/i18n/said";
import { Button, Checkbox, Dialog, ErrorNote, Field, Input, List, Row, Status } from "@/kit";
import { openPanel } from "@/shell/panel";
import { go } from "@/shell/router";
import type { Detail, Health, Installed } from "./words";

/**
 * Installing: the questions it needs (a token goes to the vault), every power it brings worst
 * first, then the steps left in order. The steps tick themselves off as connections and sign-ins
 * finish, because the installation is read again whenever they change.
 */
export function InstallDialog({ d, onClose }: { d: Detail; onClose: () => void }) {
  const call = useCall();
  const refresh = useRefreshCatalog();
  const owner = useOwner();
  const can = useCan();
  const ws = useWorkspace();
  const asleep = useAsleep();
  const ops = ["routines.save", "routines.list", "agents.get", "market.get", "market.installation"] as const;
  const supported = useHasAll(ops);
  const sample =
    d.kind === "agent" && d.source.id === "chausar" && owner && !asleep && supported && ops.every(can)
      ? prompt(d)
      : undefined;
  const [include, setInclude] = useState(false);
  const [routine, setRoutine] = useState<"saving" | "paused" | "existing">();
  const [failure, setFailure] = useState<ReturnType<typeof asError>>();
  const pending = useRef<AbortController>(null);
  useLayoutEffect(
    () => () => {
      pending.current?.abort();
      pending.current = null;
    },
    [call, owner, asleep],
  );
  const [reviewed] = useState(d.content);
  const portrait = useTemplatePortrait(
    d.kind,
    (d.about as { files?: unknown } | undefined)?.files,
    d.kind === "agent" && d.files.some(({ path }) => path === portraitFile),
  );
  const paired = d.kind === "mcp" && d.parts?.some((p) => p.kind === "skill");
  const powers = d.total ?? d.powers;
  const [values, setValues] = useState<Record<string, string>>({});
  const [made, setMade] = useState<Installed | null>(null);
  // Once the listing has acknowledged a copy, do not turn its receipt
  // back into an install form or silently follow a later reinstall.
  const [seen, setSeen] = useState(d.installed);
  if (!seen && d.installed) setSeen(d.installed);
  const replaced =
    !!seen && (seen.installation !== d.installed?.installation || seen.version !== d.installed.version);
  // Private fields must never be retained in the mutation cache or retried.
  const [adding, setAdding] = useState(false);
  const [error, setError] = useState<ReturnType<typeof asError>>();
  const add = async () => {
    if (
      pending.current ||
      seen ||
      d.installed ||
      portrait === null ||
      reviewed !== d.content ||
      !can("market.install")
    )
      return;
    const active = new AbortController();
    pending.current = active;
    try {
      setAdding(true);
      setError(undefined);
      const x = await call("market.install", {
        kind: d.kind,
        id: d.id,
        source: d.source.id,
        content: reviewed ?? "",
        values,
      });
      if (active.signal.aborted) return;
      setMade(x);
      if (include && sample) {
        setRoutine("saving");
        try {
          const result = await saveTemplateRoutine(call, d, x, ws.id, sample, active.signal);
          setRoutine(active.signal.aborted ? undefined : result);
        } catch (e) {
          if (!active.signal.aborted) setFailure(asError(e));
          setRoutine(undefined);
        }
      }
    } catch (e) {
      if (active.signal.aborted) return;
      const failure = asError(e);
      setError(failure);
      if (failure.code === "conflict" || failure.code === "not_found") refresh();
    } finally {
      if (pending.current === active) {
        setValues({});
        setAdding(false);
        pending.current = null;
      }
    }
  };
  // Opened again after it was installed (the window changed size, or the address was kept): show the result.
  const again = useOp(
    "market.installation",
    { installation: made?.installation ?? seen?.installation ?? "" },
    {
      enabled: !replaced && !!(made || seen),
      topics: [
        "connections",
        "mcp_servers",
        "providers",
        "workflows",
        "skills",
        "agents",
        "market",
        "dashboards",
      ],
    },
  );
  const done = again.data ?? made;
  // The receipt lists linked skills, including copies saved before this install.
  // A refreshed catalogue cannot tell us which ones were new at commit time.
  const appSkills = done?.kind === "mcp" && done.with.length > 0;
  const title = ours(d.identity.kind === "built_in", done?.title ?? d.title);
  const changed =
    replaced ||
    again.error?.code === "not_found" ||
    (made && seen && made.installation !== seen.installation);
  const outdated = !done && !seen && !adding && (reviewed !== d.content || !!error?.get("content"));
  if (changed || outdated)
    return (
      <Dialog
        open
        onOpenChange={(o) => !o && onClose()}
        title={title}
        actions={<Button onClick={onClose}>{t("Done")}</Button>}
      >
        <p role="status">
          {outdated
            ? t("This package changed. Close it and review the new version.")
            : t("This installation changed. Close and review it again.")}
        </p>
      </Dialog>
    );
  const saving = adding || routine === "saving";
  const missing = d.values.filter((v) => !Object.hasOwn(values, v.name) || !values[v.name]?.trim());
  return (
    <Dialog
      open
      onOpenChange={(o) => !o && !saving && onClose()}
      title={done ? t("{title} is installed", { title }) : t("Install {title}?", { title })}
      actions={
        done ? (
          <Button kind="primary" disabled={saving} onClick={onClose}>
            {t("Done")}
          </Button>
        ) : (
          <>
            <Button kind="ghost" disabled={saving} onClick={onClose}>
              {t("Not now")}
            </Button>
            <Button
              kind="primary"
              busy={adding}
              disabled={portrait === null}
              why={
                reviewed !== d.content
                  ? t("This package changed. Close it and review the new version.")
                  : d.installed
                    ? t("Reading it")
                    : missing.length > 0
                      ? t("Fill in what it needs first")
                      : undefined
              }
              onClick={() => void add()}
            >
              {t("Install")}
            </Button>
          </>
        )
      }
    >
      {again.error ? (
        <ErrorNote error={again.error} onRetry={() => void again.refetch()} />
      ) : done ? (
        <div className="flex flex-col gap-4">
          <p className="text-sm text-fg2 wrap-anywhere">
            {t("Workspace · {name}", { name: ws.name })} · {t("Version {version}", { version: done.version })}
          </p>
          {done.with.length > 0 && (
            <p className="text-fg2 wrap-anywhere">
              {appSkills
                ? t("Skills for this app · {names}", {
                    names: done.with.map((name) => ours(d.identity.kind === "built_in", name)).join(", "),
                  })
                : t("Also installed: {names}", { names: done.with.join(", ") })}
            </p>
          )}
          {appSkills && (
            <p className="text-sm text-fg2">
              {t("Saved skills stay unchanged. Review any new skills before using them.")}{" "}
              {t("Sign in and choose tools separately in Connections.")}
            </p>
          )}
          {routine && (
            <p role="status">
              {routine === "saving"
                ? t("Saving the paused routine…")
                : routine === "existing"
                  ? t("Kept the existing schedule.")
                  : t("Routine saved paused. Review it in Routines before switching it on.")}
            </p>
          )}
          {failure && (
            <div>
              <p>{t("The agent is installed. Check Routines before adding a schedule.")}</p>
              <ErrorNote error={failure} />
            </div>
          )}
          {done.kind === "agent" && !saving && (
            <div>
              <Launch x={{ ...d, installed: done }} known={done} leave={onClose} />
            </div>
          )}
          {done.kind === "mcp" && !saving && done.health.next && done.health.next.action !== "open" && (
            <div>
              <Launch x={{ ...d, installed: done }} known={done} leave={onClose} />
            </div>
          )}
          {!saving && <Assignment d={d} x={done} leave={onClose} />}
          {!saving && <Steps x={done} leave={onClose} />}
          {done.health.next && !hasStep(done, done.health.next) ? (
            <NextButton next={done.health.next} leave={onClose} />
          ) : (
            !done.health.next &&
            done.kind !== "agent" && (
              <div>
                <Launch x={{ ...d, installed: done }} known={done} leave={onClose} />
              </div>
            )
          )}
          {done.notes.map((n) => (
            <p key={n} className="text-sm text-fg2">
              {said(n)}
            </p>
          ))}
        </div>
      ) : (
        <div className="flex flex-col gap-4">
          <p className="text-sm text-fg2 wrap-anywhere">
            {t("Workspace · {name}", { name: ws.name })} · {d.source.title} · {d.version}
          </p>
          <TemplatePortrait src={portrait} />
          <PackageReview d={d} />
          {paired && (
            <p role="status" className="text-sm text-fg2">
              {adding
                ? t("Saving the reviewed skills and app…")
                : t(
                    "New skills wait for your review. No tools are selected. Sign in and choose access separately in Connections.",
                  )}
            </p>
          )}
          {!paired && (d.kind === "skill" || d.parts?.some((p) => p.kind === "skill")) && (
            <p className="text-sm text-fg2">
              {t(
                "Agents using the workspace defaults get these skills. Review individual access after installing.",
              )}
            </p>
          )}
          {!paired && (d.kind === "mcp" || d.parts?.some((p) => p.kind === "mcp")) && (
            <p className="text-sm text-fg2">
              {t("Every tool this server lists can be used, including tools it adds later.")}{" "}
              {t("Use Manage to restrict tools before checking the server.")}
            </p>
          )}
          {d.values.map((v) => (
            <Field
              key={v.name}
              label={said(v.question)}
              hint={
                v.kind === "arg"
                  ? t("Program argument · {name}", { name: v.name })
                  : v.kind === "header"
                    ? t("Private header · {name}", { name: v.name })
                    : t("Environment variable · {name}", { name: v.name })
              }
              error={error?.data && missing.some((m) => m.name === v.name) ? t("Needed") : undefined}
            >
              <Input
                type={v.secret ? "password" : "text"}
                autoComplete={v.secret ? "new-password" : "off"}
                disabled={adding || reviewed !== d.content}
                value={reviewed === d.content && Object.hasOwn(values, v.name) ? values[v.name] : ""}
                onChange={(e) => setValues((x) => ({ ...x, [v.name]: e.target.value }))}
              />
            </Field>
          ))}
          {d.parts && d.parts.length > 0 && (
            <div>
              <p className="mb-1 font-medium">{t("Included in this installation")}</p>
              <ul className="list-disc space-y-2 pl-5 wrap-anywhere">
                {d.parts.map((part) => (
                  <li key={part.kind + "/" + part.id}>
                    {ours(part.identity.kind === "built_in", part.title)} · {part.version} · {part.publisher}{" "}
                    · {part.source}
                    <p className="text-sm text-fg2">
                      {ours(part.identity.kind === "built_in", part.summary)}
                    </p>
                  </li>
                ))}
              </ul>
            </div>
          )}
          {powers.length > 0 && (
            <div>
              <p className="mb-1 text-fg2">
                {t("Installing allows only this, for exactly the files on its page:")}
              </p>
              <ul className="list-disc space-y-1 pl-5">
                {powers.map((p) => (
                  <li key={`${p.effect}-${p.words}`}>
                    {said(p.words)}
                    <PowerDetails power={p} />
                  </li>
                ))}
              </ul>
            </div>
          )}
          {sample && !d.installed && (
            <div className="space-y-1">
              <Checkbox
                checked={include}
                onChange={setInclude}
                disabled={adding}
                label={t("Include a paused routine")}
              />
              <p className="text-sm text-fg2">
                {templateSchedule(d).label} · {ws.timezone}
              </p>
              <p className="text-sm text-fg2">{sample}</p>
            </div>
          )}
          {d.needs.some((n) => !n.ready) && (
            <p className="text-fg2">
              {t("After it is installed, Chausar walks you through what it still needs.")}
            </p>
          )}
          {error && (
            <p role="alert" className="text-fail">
              {said(error.message)}
            </p>
          )}
          {error?.recovery && <p className="text-fg2">{said(error.recovery)}</p>}
        </div>
      )}
    </Dialog>
  );
}

/** The steps still to take, in order, each with the button that takes it. */
export function Steps({ x, leave }: { x: Installed; leave?: () => void }) {
  const can = useCan();
  const owner = useOwner();
  const [selected, setSelected] = useState<string>();
  const connect =
    owner &&
    can("connectors.list") &&
    can("connections.list") &&
    can("connections.start") &&
    can("connections.finish");
  const apps = x.kind === "agent" ? x.steps.filter((s) => s.action === "connect") : [];
  const other = x.kind === "agent" ? x.steps.filter((s) => s.action !== "connect") : x.steps;
  if (!apps.length && !other.length) return null;
  return (
    <>
      {apps.length > 0 && (
        <section aria-label={t("Apps to set up")} className="space-y-2">
          <h4 className="font-medium">{t("Apps to set up")}</h4>
          <p className="text-sm text-fg2">
            {t("You can set these up now or return later. Connecting an app does not give the agent access.")}
          </p>
          <div className="flex flex-wrap gap-2">
            {apps.map((s) =>
              s.done ? (
                <span key={s.target} className="text-sm">
                  {said(s.label)} · {t("Connected")}
                </span>
              ) : connect && s.target ? (
                <Button size="sm" key={s.target} onClick={() => setSelected(s.target!)}>
                  {said(s.label)}
                </Button>
              ) : (
                <span key={s.target} className="text-sm text-fg2">
                  {said(s.label)}
                </span>
              ),
            )}
          </div>
          {!connect && apps.some((s) => !s.done) && (
            <p className="text-sm text-fg2">{t("Ask the owner to connect these apps.")}</p>
          )}
          {selected && <TemplateAppSetup id={selected} close={() => setSelected(undefined)} />}
        </section>
      )}
      {other.length > 0 && (
        <List>
          {other.map((s) => (
            <Row
              key={s.action + "-" + (s.target ?? "")}
              title={<span className="font-normal whitespace-normal wrap-anywhere">{said(s.label)}</span>}
              meta={s.done ? <Status tone="done">{t("Done")}</Status> : <NextButton next={s} leave={leave} />}
            />
          ))}
        </List>
      )}
    </>
  );
}

type Next = NonNullable<Health["next"]>;

/** A health warning can name a step that already has its own button. */
export function hasStep(x: Installed | undefined, next: Next) {
  return x?.steps.some((s) => !s.done && s.action === next.action && s.target === next.target);
}

/** Take the next step where it is done: the connection, the server, the AI settings, the workflow. */
export function NextButton({ next, leave }: { next: Next; leave?: () => void }) {
  const [skill, setSkill] = useState(false);
  function navigate(open: () => void) {
    leave?.();
    open();
  }
  const test = useAction("mcp.test");
  const access = useAgentAccess();
  const owner = useOwner();
  const target = next.target ?? "";
  const label = said(next.label);
  const can = useCan();
  switch (next.action) {
    case "connect":
      if (!can("connectors.get") || !can("connections.start")) return null;
      return (
        <Button size="sm" onClick={() => navigate(() => openPanel("connector", target))}>
          {label}
        </Button>
      );
    case "sign_in":
      return owner && can("mcp.list") && can("mcp.sign_in") && target ? (
        <Button size="sm" onClick={() => navigate(() => openPanel("mcp", target))}>
          {t("Review sign-in")}
        </Button>
      ) : null;
    case "start":
      if (!owner || !target || !can("mcp.test")) return null;
      return (
        <Button size="sm" busy={test.isPending} onClick={() => test.mutate({ id: target })}>
          {next.label === "Check" ? t("Check") : t("Start it")}
        </Button>
      );
    case "ai":
      return (
        <Button size="sm" onClick={() => navigate(() => go("/settings/ai"))}>
          {t("Connect an AI")}
        </Button>
      );
    case "publish":
    case "open": {
      if (target.startsWith("agt_") && (!can("agents.get") || !access([target], "view"))) return null;
      if (target.startsWith("skl_") && !can("skills.get")) return null;
      if (target.startsWith("mcp_") && !can("mcp.list")) return null;
      if (target.startsWith("skl_"))
        return (
          <>
            <Button size="sm" onClick={() => setSkill(true)}>
              {t("Open it")}
            </Button>
            {skill && <SkillWindow id={target} onClose={() => setSkill(false)} />}
          </>
        );
      const to = where(target);
      return to ? (
        <Button size="sm" onClick={() => navigate(to)}>
          {t("Open it")}
        </Button>
      ) : (
        <span className="text-sm text-fg2">{label}</span>
      );
    }
    default:
      return <span className="text-sm text-fg2">{label}</span>;
  }
}

/** Where a part an install made is opened, by the kind its id says it is. */
function where(id: string): (() => void) | null {
  if (id.startsWith("agt_")) return () => openPanel("agent", id);
  if (id.startsWith("rtn_")) return () => openPanel("routine", id);
  if (id.startsWith("wfl_")) return () => go(`/workflows/${id}`);
  if (id.startsWith("dsh_")) return () => go(`/dashboards/${id}`);
  if (id.startsWith("mcp_")) return () => openPanel("mcp", id);
  return null;
}
