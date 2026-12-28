import { useQueryClient } from "@tanstack/react-query";
import { useState } from "react";
import type { AcpEntry } from "@/contracts";
import { useAction, useCurrentServer, useHasAll, useOp, useStatus } from "@/engine";
import { t } from "@/i18n";
import { Button, Dialog, ErrorNote, Field, Input, Select, toast } from "@/kit";
import { go } from "@/shell/router";

export function AcpRegistry() {
  const available = useHasAll(["providers.acp_catalog", "providers.install_acp"]);
  const server = useCurrentServer();
  const me = useOp("people.me", {}, { topics: ["devices", "workspaces"] });
  const online = useStatus().state === "online";
  if (
    !online ||
    !available ||
    me.error ||
    !me.data?.host_owner ||
    globalThis.window?.__CHAUSAR__?.url !== server.url
  )
    return null;
  return <RegistryButton key={server.url} />;
}

function RegistryButton() {
  const [open, show] = useState(false);
  return (
    <>
      <Button onClick={() => show(true)}>{t("Browse ACP programs")}</Button>
      {open && <RegistryDialog close={() => show(false)} />}
    </>
  );
}

export function RegistryDialog({ close }: { close: () => void }) {
  const client = useQueryClient();
  const [filter, search] = useState("");
  const [id, choose] = useState<string>();
  const catalog = useAction("providers.acp_catalog", { quiet: true });
  const open = (program: string) => {
    close();
    go(`/settings/ai?program=${encodeURIComponent(program)}`);
  };
  const install = useAction("providers.install_acp", {
    quiet: true,
    onSuccess: () => void client.invalidateQueries({ queryKey: ["providers.list"] }),
  });
  const busy = catalog.isPending || install.isPending;
  const entries = catalog.data?.filter((e) =>
    `${e.name} ${e.id}`.toLowerCase().includes(filter.trim().toLowerCase()),
  );
  const selected = entries?.find((e) => e.id === id);
  const error = catalog.error ?? install.error;
  return (
    <Dialog
      open
      width="sm"
      title={t("Browse ACP programs")}
      about={t(
        "Loading the public ACP registry checks for known programs on this computer. It does not start them.",
      )}
      onOpenChange={(v) => !v && !busy && close()}
      actions={
        <>
          <Button disabled={busy} onClick={close}>
            {t("Close")}
          </Button>
          <Button
            busy={catalog.isPending}
            disabled={busy}
            kind={selected ? "plain" : "primary"}
            onClick={() => {
              choose(undefined);
              search("");
              install.reset();
              catalog.mutate({});
            }}
          >
            {catalog.data || error ? t("Refresh catalog") : t("Load catalog")}
          </Button>
          {selected?.provider_id ? (
            <Button
              kind="primary"
              disabled={busy}
              onClick={() => selected.provider_id && open(selected.provider_id)}
            >
              {t("Open program settings")}
            </Button>
          ) : (
            selected?.download && (
              <Button
                kind="primary"
                busy={install.isPending}
                disabled={busy || !!error}
                onClick={() =>
                  install.mutate(
                    { id: selected.id, revision: selected.revision, agreed: true },
                    {
                      onSuccess: (p) => {
                        toast(t("{name} was added. Choose Use it to connect and test it.", { name: p.name }));
                        open(p.id);
                      },
                    },
                  )
                }
              >
                {t("Install without starting")}
              </Button>
            )
          )}
        </>
      }
    >
      <div className="grid min-w-0 gap-3 text-sm">
        {error && <ErrorNote error={error} />}
        {catalog.data && (
          <>
            <Field label={t("Find an ACP program")}>
              <Input
                value={filter}
                disabled={busy}
                onChange={(e) => {
                  search(e.target.value);
                  choose(undefined);
                }}
              />
            </Field>
            {entries?.length ? (
              <Select
                label={t("ACP program")}
                placeholder={t("Choose a program")}
                disabled={busy}
                options={entries.map((e) => ({
                  value: e.id,
                  label: `${e.name} · ${e.id} · ${availability(e)}`,
                }))}
                value={id}
                onChange={choose}
              />
            ) : (
              <p role="status">{t("No matching programs. Try another name or refresh the catalog.")}</p>
            )}
            {selected && <AcpReview entry={selected} />}
          </>
        )}
      </div>
    </Dialog>
  );
}

function availability(entry: AcpEntry) {
  if (entry.installed) return t("Installed");
  if (entry.provider_id) return t("In AI settings");
  return entry.download ? t("Available to install") : t("Manual setup");
}

export function AcpReview({ entry }: { entry: AcpEntry }) {
  const binary = entry.download;
  return (
    <div role="status" className="grid min-w-0 gap-2 wrap-anywhere">
      <p className="font-medium">
        {entry.name} · {entry.id} · {entry.version} · {entry.target}
      </p>
      {entry.provider_id ? (
        <p>
          {entry.installed
            ? t("A copy was found. Check its version and connection in AI settings.")
            : t("This program already has a setup in AI settings.")}
        </p>
      ) : binary ? (
        <>
          <p>{t("Check the publisher and SHA-256 with a source you trust. Anyone can publish a program.")}</p>
          <code dir="ltr">{binary.archive}</code>
          <code dir="ltr">SHA-256 · {binary.sha256}</code>
          <p>{t("Program and arguments")}</p>
          <code dir="ltr">{[binary.command, ...binary.args].join(" ")}</code>
          <p>
            {t(
              "Chausar saves a private copy as {name}. Connecting later can run its tools and send a paid test message.",
              { name: `ACP · ${entry.id}` },
            )}
          </p>
        </>
      ) : (
        <>
          {entry.packages.map((p) => (
            <span key={p} dir="ltr">
              {p}
            </span>
          ))}
          <p>
            {t(
              "No supported download for this computer. If you trust an installed copy, use Add your own and enter its command.",
            )}
          </p>
        </>
      )}
    </div>
  );
}
