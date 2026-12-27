import { useState } from "react";
import { SkillWindow } from "@/features/agents/skills";
import { Assignment } from "./assignment";
import { Launch } from "./launch";
import { useAction, useOp } from "@/engine";
import { t } from "@/i18n";
import { said } from "@/i18n/said";
import { Button, Dialog, Field, Input, List, Row, Status, toast } from "@/kit";
import { openPanel } from "@/shell/panel";
import { go } from "@/shell/router";
import type { Detail, Health, Installed } from "./words";

/**
 * Installing: the questions it needs (a token goes to the vault), every power it brings worst
 * first, then the steps left in order. The steps tick themselves off as connections and sign-ins
 * finish, because the installation is read again whenever they change.
 */
export function InstallDialog({ d, onClose }: { d: Detail; onClose: () => void }) {
  const [reviewed] = useState(d.content);
  const powers = d.total ?? d.powers;
  const [values, setValues] = useState<Record<string, string>>({});
  const [made, setMade] = useState<Installed | null>(null);
  const install = useAction("market.install", { onSuccess: setMade, quiet: true });
  // Opened again after it was installed (the window changed size, or the address was kept): show the result.
  const again = useOp(
    "market.installation",
    { installation: made?.installation ?? d.installed?.installation ?? "" },
    {
      enabled: !!made || !!d.installed,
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
  const missing = d.values.filter((v) => !values[v.name]?.trim());
  return (
    <Dialog
      open
      onOpenChange={(o) => !o && onClose()}
      title={done ? t("{title} is installed", { title: d.title }) : t("Install {title}?", { title: d.title })}
      actions={
        done ? (
          <Button kind="primary" onClick={onClose}>
            {t("Done")}
          </Button>
        ) : (
          <>
            <Button kind="ghost" onClick={onClose}>
              {t("Not now")}
            </Button>
            <Button
              kind="primary"
              busy={install.isPending}
              why={
                reviewed !== d.content
                  ? t("This package changed. Close it and review the new version.")
                  : d.installed
                    ? t("Reading it")
                    : missing.length > 0
                      ? t("Fill in what it needs first")
                      : undefined
              }
              onClick={() =>
                install.mutate({
                  kind: d.kind,
                  id: d.id,
                  source: d.source.id,
                  content: reviewed ?? "",
                  values,
                })
              }
            >
              {t("Install")}
            </Button>
          </>
        )
      }
    >
      {done ? (
        <div className="flex flex-col gap-4">
          {done.with.length > 0 && (
            <p className="text-fg2">{t("Also installed: {names}", { names: done.with.join(", ") })}</p>
          )}
          <Assignment d={d} x={done} leave={onClose} />
          <Steps x={done} leave={onClose} />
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
          {d.values.map((v) => (
            <Field
              key={v.name}
              label={said(v.question)}
              error={install.error?.data && missing.some((m) => m.name === v.name) ? t("Needed") : undefined}
            >
              <Input
                type={v.secret ? "password" : "text"}
                autoComplete="off"
                value={values[v.name] ?? ""}
                onChange={(e) => setValues((x) => ({ ...x, [v.name]: e.target.value }))}
              />
            </Field>
          ))}
          {d.parts && d.parts.length > 0 && (
            <div>
              <p className="mb-1 font-medium">{t("Included in this installation")}</p>
              <ul className="list-disc space-y-2 pl-5">
                {d.parts.map((part) => (
                  <li key={part.kind + "/" + part.id}>
                    {part.title} · {part.version} · {part.publisher}
                    <p className="text-sm text-fg2">{part.summary}</p>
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
                  <li key={`${p.effect}-${p.words}`}>{said(p.words)}</li>
                ))}
              </ul>
            </div>
          )}
          {d.needs.some((n) => !n.ready) && (
            <p className="text-fg2">
              {t("After it is installed, Chausar walks you through what it still needs.")}
            </p>
          )}
          {install.error && <p className="text-fail">{said(install.error.message)}</p>}
          {install.error?.recovery && <p className="text-fg2">{said(install.error.recovery)}</p>}
        </div>
      )}
    </Dialog>
  );
}

/** The steps still to take, in order, each with the button that takes it. */
export function Steps({ x, leave }: { x: Installed; leave?: () => void }) {
  if (x.steps.length === 0) return null;
  return (
    <List>
      {x.steps.map((s) => (
        <Row
          key={`${s.action}-${s.target ?? ""}`}
          title={<span className="font-normal">{said(s.label)}</span>}
          meta={
            s.done ? (
              <Status tone="done">{t("Done")}</Status>
            ) : (
              <NextButton next={{ label: s.label, action: s.action, target: s.target }} leave={leave} />
            )
          }
        />
      ))}
    </List>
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
  const signIn = useAction("mcp.sign_in");
  const [url, setUrl] = useState<string>();
  function launch(result: unknown) {
    const raw = (result as { open_url?: unknown } | null)?.open_url;
    if (typeof raw === "string" && URL.canParse(raw)) {
      const dest = new URL(raw);
      const local = dest.protocol === "http:" && ["localhost", "127.0.0.1", "[::1]"].includes(dest.hostname);
      if (!dest.username && !dest.password && (dest.protocol === "https:" || local)) {
        setUrl(dest.href);
        window.open(dest.href, "_blank", "noopener,noreferrer");
        return;
      }
    }
    toast(t("Could not open sign-in. Try again from Connections."));
  }
  const target = next.target ?? "";
  const label = said(next.label);
  switch (next.action) {
    case "connect":
      return (
        <Button size="sm" onClick={() => navigate(() => openPanel("connector", target))}>
          {label}
        </Button>
      );
    case "sign_in":
      return (
        <Button
          size="sm"
          busy={signIn.isPending}
          onClick={() =>
            url
              ? window.open(url, "_blank", "noopener,noreferrer")
              : signIn.mutate({ id: target }, { onSuccess: launch })
          }
        >
          {url ? t("Reopen browser") : t("Sign in")}
        </Button>
      );
    case "start":
      return (
        <Button size="sm" busy={test.isPending} onClick={() => test.mutate({ id: target })}>
          {t("Start it")}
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
  if (id.startsWith("wfl_")) return () => go(`/workflows/${id}`);
  if (id.startsWith("dsh_")) return () => go(`/dashboards/${id}`);
  if (id.startsWith("mcp_")) return () => openPanel("mcp", id);
  return null;
}
