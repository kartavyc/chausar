import { useState } from "react";
import { useCurrentServer, useHas, useHasAll, useOp, useStatus, useWorkspace } from "@/engine";
import { Billing } from "@/features/billing/screen";
import { AgentFiles } from "@/features/files/agent-files";
import { agentRoot, useAgentOwner } from "@/features/files/agent-scope";
import { terminalUrl } from "@/features/files/sessions";
import { t } from "@/i18n";
import { Button, Facts, Field, Load, Section, Select, bytes } from "@/kit";
import { Link } from "@/shell/router";
import { SettingTarget } from "./target";

export function ServerStorage() {
  const [open, setOpen] = useState(false);
  const managed = useHasAll([
    "billing.connection",
    "billing.snapshot",
    "billing.server_review",
    "billing.server_order",
  ]);
  const online = useStatus().state === "online";
  const workspace = useWorkspace();
  const server = useCurrentServer();
  if (!online) return null;
  return (
    <>
      {managed && (
        <SettingTarget name="managed-server" className="mb-10 last:mb-0">
          <Section title={t("Managed server")}>
            <Button aria-expanded={open} onClick={() => setOpen(!open)}>
              {open ? t("Hide provider report") : t("Check plans and storage with the provider")}
            </Button>
            {open && (
              <div className="mt-3">
                <Billing managed />
              </div>
            )}
          </Section>
        </SettingTarget>
      )}
      <SettingTarget name="server-storage" className="mb-10 last:mb-0">
        <Section title={t("Storage on {server}", { server: server.name })}>
          <Storage key={workspace.id} />
        </Section>
      </SettingTarget>
    </>
  );
}

function Storage() {
  const ws = useWorkspace();
  const disk = useOp("system.resources", {}, { every: 30000 });
  const usage = useOp("files.usage", {}, { every: 30000 });
  const processes = useOp("terminals.list", {}, { every: 15000 });
  const owner = useAgentOwner();
  const showFiles = useHasAll(["agents.list", "agents.get", "files.list"]) && owner;
  const agents = useOp("agents.list", {}, { enabled: showFiles });
  const [chosen, choose] = useState("");
  const selected = agents.data?.find((a) => a.id === chosen);
  const dir = agentRoot(selected, chosen, ws.id);
  const terminals = useHasAll(["terminals.list", "terminals.get"]);
  const resources = useHas("system.resources");
  const files = useHas("files.usage");
  return (
    <div className="space-y-4">
      {resources && (
        <Load query={disk} rows={1}>
          {(r) => (
            <Facts
              rows={[
                [
                  t("Disk space used"),
                  r.disk_total > 0 && r.disk_total >= r.disk_free
                    ? t("{used} of {limit}", {
                        used: bytes(r.disk_total - r.disk_free),
                        limit: bytes(r.disk_total),
                      })
                    : t("Not reported"),
                ],
              ]}
            />
          )}
        </Load>
      )}
      <h3 className="font-semibold">{ws.name}</h3>
      {files && (
        <Load query={usage} rows={1}>
          {(u) => (
            <Facts
              rows={[
                [t("Current files"), bytes(u.live_bytes)],
                [t("Including history and trash"), bytes(u.stored_bytes)],
              ]}
            />
          )}
        </Load>
      )}
      {terminals && (
        <div>
          <h4 className="mb-1 font-medium">{t("Running terminals and processes")}</h4>
          <Load query={processes} rows={1}>
            {(rows) =>
              rows.length ? (
                <ul className="max-h-52 divide-y divide-line overflow-auto">
                  {rows.map((p) => (
                    <li key={p.id} className="py-1">
                      <Link className="text-accent-text underline" to={terminalUrl(p)}>
                        <bdi>{p.title}</bdi>
                      </Link>
                      {p.pid != null && (
                        <span className="ml-2 text-fg2">{t("Process {id}", { id: p.pid })}</span>
                      )}
                    </li>
                  ))}
                </ul>
              ) : (
                <p className="text-fg2">{t("No terminal or process is running in this workspace.")}</p>
              )
            }
          </Load>
        </div>
      )}
      {showFiles && (
        <Load query={agents} rows={1}>
          {(rows) => {
            const options = rows
              .filter((a) => agentRoot(a, a.id, ws.id))
              .map((a) => ({ value: a.id, label: a.name }));
            return options.length ? (
              <>
                <Field label={t("Agent files")}>
                  <Select
                    value={dir ? chosen : ""}
                    onChange={choose}
                    options={options}
                    placeholder={t("Choose an agent")}
                  />
                </Field>
                {selected && dir && <AgentFiles key={selected.id + dir} agent={selected} dir={dir} />}
              </>
            ) : (
              <p className="text-fg2">{t("No agent folders are available in this workspace.")}</p>
            );
          }}
        </Load>
      )}
    </div>
  );
}
