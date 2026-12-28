import { ImportSkill } from "./import-skill";
import { ImportRepository } from "./import-repository";
import { useRef, useState } from "react";
import { useAction, useOp } from "@/engine";
import { t } from "@/i18n";
import { said } from "@/i18n/said";
import {
  Button,
  Checkbox,
  Dialog,
  Empty,
  Facts,
  Field,
  Input,
  List,
  Load,
  Row,
  Section,
  Segmented,
  Select,
  Status,
  Time,
  confirm,
  toast,
} from "@/kit";
import { openPanel } from "@/shell/panel";
import { useChecks } from "./updates";
import { useCan, useOwner } from "@/shell/role";
import { packageRef } from "./index";
import { save } from "./package-panel";
import { kindName } from "./words";

/** Where packages come from, bringing one in from a file, and sharing your own. */
export function Sources() {
  const can = useCan();
  const owner = useOwner();
  const checks = useChecks();
  const list = useOp("market.sources", {});
  const [adding, setAdding] = useState(false);
  const refresh = useAction("market.source_refresh", { onSuccess: () => toast(t("Read again")) });
  const remove = useAction("market.source_remove");
  return (
    <>
      <Section
        title={t("Sources")}
        aside={
          can("market.source_add") && (
            <Button size="sm" onClick={() => setAdding(true)}>
              {t("Add a source")}
            </Button>
          )
        }
      >
        <p className="mb-2 text-fg2">
          {t("Chausar's own catalogue is always here. Nothing else is read unless you add it.")}
        </p>
        <Load
          query={list}
          empty={<Empty title={t("No other sources yet.")} />}
          isEmpty={(v) => v.length === 0}
        >
          {(v) => (
            <List>
              {v.map((s) => (
                <Row
                  key={s.id}
                  title={s.title}
                  stack
                  sub={
                    <>
                      <span>
                        {s.problem ? (
                          said(s.problem)
                        ) : s.read_at ? (
                          <>
                            {s.location} · {t("Read")} <Time at={s.read_at} />
                          </>
                        ) : (
                          s.location
                        )}
                      </span>
                      {s.kind === "address" && owner && can("market.source_refresh") && (
                        <span className="mt-2 block">
                          <Checkbox
                            checked={checks.enabled?.[s.id] !== undefined}
                            onChange={(on) => checks.set(s.id, on)}
                            label={t("Check daily on this device")}
                          />
                        </span>
                      )}
                    </>
                  }
                  meta={
                    s.problem ? (
                      <Status tone="trouble">{t("Not read")}</Status>
                    ) : s.organisation ? (
                      <span className="text-mute">{t("Your organisation")}</span>
                    ) : null
                  }
                  actions={
                    <>
                      {s.kind === "address" && can("market.source_refresh") && (
                        <Button
                          size="sm"
                          busy={refresh.isPending}
                          onClick={() => refresh.mutate({ id: s.id })}
                        >
                          {t("Read again")}
                        </Button>
                      )}
                      {can("market.source_remove") && (
                        <Button
                          size="sm"
                          kind="ghost"
                          onClick={async () => {
                            if (
                              await confirm({
                                title: t("Remove {title}?", { title: s.title }),
                                about: t("What you installed from it stays."),
                                action: t("Remove"),
                              })
                            )
                              remove.mutate({ id: s.id }, { onSuccess: () => checks.set(s.id, false) });
                          }}
                        >
                          {t("Remove")}
                        </Button>
                      )}
                    </>
                  }
                  showActions
                />
              ))}
            </List>
          )}
        </Load>
      </Section>
      {owner && list.data?.some((s) => s.kind === "address") && (
        <p className="text-sm text-fg2">
          {t("Daily checks run while this workspace is open. You choose which updates to install.")}
        </p>
      )}
      <ImportSkill explain />
      <ImportRepository />
      {can("market.import") && <Bring />}
      {can("market.export") && <Share />}
      {adding && <AddSource onClose={() => setAdding(false)} />}
    </>
  );
}

function AddSource({ onClose }: { onClose: () => void }) {
  const [kind, setKind] = useState<"folder" | "address">("folder");
  const [location, setLocation] = useState("");
  const [title, setTitle] = useState("");
  const [org, setOrg] = useState(false);
  const add = useAction("market.source_add", { onSuccess: onClose, quiet: true });
  return (
    <Dialog
      open
      onOpenChange={(o) => !o && onClose()}
      title={t("Add a source")}
      actions={
        <>
          <Button kind="ghost" onClick={onClose}>
            {t("Cancel")}
          </Button>
          <Button
            kind="primary"
            busy={add.isPending}
            why={location.trim() ? undefined : t("Say where it is first")}
            onClick={() =>
              add.mutate({ kind, location: location.trim(), title: title.trim() || null, organisation: org })
            }
          >
            {kind === "address" ? t("Add and read it") : t("Add")}
          </Button>
        </>
      }
    >
      <div className="flex flex-col gap-4">
        <Segmented<"folder" | "address">
          label={t("Where")}
          value={kind}
          onChange={setKind}
          options={[
            { value: "folder", label: t("A folder") },
            { value: "address", label: t("An address") },
          ]}
        />
        <Field
          label={kind === "folder" ? t("The folder's full path") : t("The https address")}
          hint={
            kind === "folder"
              ? t("Also a shared folder. Chausar reads it each time you look.")
              : t("Read once now. You can turn on daily checks later.")
          }
          error={add.error ? said(add.error.message) : undefined}
        >
          <Input autoFocus value={location} onChange={(e) => setLocation(e.target.value)} />
        </Field>
        <Field label={t("Name")} optional>
          <Input value={title} onChange={(e) => setTitle(e.target.value)} />
        </Field>
        <Checkbox checked={org} onChange={setOrg} label={t("It holds my organisation's own packages")} />
      </div>
    </Dialog>
  );
}

/** A package someone sent as a file: kept under Imported to look at, never installed by itself. */
export function Bring({ afterImport }: { afterImport?: () => void }) {
  const file = useRef<HTMLInputElement>(null);
  const bring = useAction("market.import", {
    onSuccess: (x) => {
      toast(t("Brought in. Look it over before installing."));
      afterImport?.();
      openPanel("package", packageRef({ kind: x.kind, id: x.id, source: { id: x.source } }));
    },
  });
  return (
    <Section title={t("From a file")}>
      <p className="mb-2 text-fg2">{t("A package someone shared with you, as a .chausar.json file.")}</p>
      <input
        ref={file}
        type="file"
        accept=".json,application/json"
        className="sr-only"
        aria-label={t("Choose a package file")}
        onChange={async (e) => {
          const f = e.target.files?.[0];
          if (f) bring.mutate({ text: await f.text() });
          e.target.value = "";
        }}
      />
      <Button busy={bring.isPending} onClick={() => file.current?.click()}>
        {t("Bring in a file")}
      </Button>
    </Section>
  );
}

type Own = "agent" | "skill" | "workflow" | "dashboard";

export function useOwnItems(kind: Own | "playbook") {
  const agents = useOp("agents.list", {}, { enabled: kind === "agent" });
  const skills = useOp("skills.list", {}, { enabled: kind === "skill" });
  const flows = useOp("workflows.list", {}, { enabled: kind === "workflow" });
  const boards = useOp("dashboards.list", {}, { enabled: kind === "dashboard" });
  const books = useOp("playbooks.installed", {}, { enabled: kind === "playbook", topics: ["playbooks"] });
  const list =
    (books.data as { installations?: { installation: string; title: string; state: string }[] } | undefined)
      ?.installations ?? [];
  const query = { agent: agents, skill: skills, workflow: flows, dashboard: boards, playbook: books }[kind];
  const choices =
    kind === "playbook"
      ? list.filter((x) => x.state !== "removed").map((x) => ({ value: x.installation, label: x.title }))
      : kind === "agent"
        ? (agents.data ?? []).map((a) => ({ value: a.id, label: a.name }))
        : kind === "skill"
          ? (skills.data ?? []).map((s) => ({ value: s.id, label: s.name }))
          : kind === "workflow"
            ? (flows.data?.workflows ?? []).map((w) => ({ value: w.id, label: w.title }))
            : (boards.data ?? []).map((d) => ({ value: d.id, label: d.title }));
  return { choices, query, agents: agents.data };
}

/** Share one of your own as a file, signed with your key when you made one. */
function Share() {
  const me = useOp("market.identity", {});
  const [name, setName] = useState("");
  const make = useAction("market.identity_make");
  const [kind, setKind] = useState<Own>("agent");
  const [item, setItem] = useState<string | null>(null);
  const share = useAction("market.export", { onSuccess: (f) => save(f.filename, f.text) });
  const { choices } = useOwnItems(kind);
  return (
    <Section title={t("Share your own")}>
      <Load query={me} rows={1}>
        {(id) =>
          id ? (
            <Facts
              rows={[
                [t("Signed as"), id.name],
                [t("Key"), id.fingerprint],
              ]}
            />
          ) : (
            <div className="mb-4 flex flex-wrap items-end gap-2">
              <Field
                label={t("Your name on what you share")}
                hint={t("Others see it, with a key that proves a file came from you unchanged.")}
              >
                <Input value={name} onChange={(e) => setName(e.target.value)} />
              </Field>
              <Button
                busy={make.isPending}
                why={name.trim() ? undefined : t("Give a name first")}
                onClick={() => make.mutate({ name: name.trim() })}
              >
                {t("Make my key")}
              </Button>
            </div>
          )
        }
      </Load>
      <div className="mt-4 flex flex-wrap items-end gap-2">
        <Select<Own>
          label={t("Kind")}
          value={kind}
          onChange={(v) => {
            setKind(v);
            setItem(null);
          }}
          options={(["agent", "skill", "workflow", "dashboard"] as Own[]).map((k) => ({
            value: k,
            label: kindName(k),
          }))}
        />
        <Select<string> label={t("Which")} value={item} onChange={setItem} options={choices} />
        <Button
          busy={share.isPending}
          why={item ? undefined : t("Choose one first")}
          onClick={() => item && share.mutate({ kind, item })}
        >
          {t("Save as a file")}
        </Button>
      </div>
      <p className="mt-2 text-sm text-mute">{t("No secrets, memories or conversations go into the file.")}</p>
    </Section>
  );
}
