import { useState } from "react";
import { useQueryClient } from "@tanstack/react-query";
import { RefreshCw } from "lucide-react";
import { useAction, useCurrentServer, useHas, useOp, useStatus } from "@/engine";
import type { LocalServer } from "@/engine/ops";
import { t } from "@/i18n";
import { Button, Dialog, ErrorNote, Field, Input, Select, toast } from "@/kit";
import { ScopeNote } from "./accounts";

export type LocalServerAddress = Pick<LocalServer, "name" | "base_url">;

export function useLocalServerDiscovery() {
  const supported = useHas("providers.find_local_servers");
  const server = useCurrentServer();
  const me = useOp("people.me", {}, { topics: ["devices", "workspaces"] });
  const online = useStatus().state === "online";
  return (
    supported &&
    online &&
    !me.error &&
    me.data?.host_owner === true &&
    globalThis.window?.__CHAUSAR__?.url === server.url
  );
}

export function LocalServerDiscovery({
  close,
  manual,
}: {
  close: () => void;
  manual: (server: LocalServerAddress) => void;
}) {
  const client = useQueryClient();
  const [results, setResults] = useState<LocalServer[]>();
  const [chosen, setChosen] = useState<LocalServer>();
  const [model, setModel] = useState<string>();
  const [name, setName] = useState("");
  const scan = useAction("providers.find_local_servers", { quiet: true, onSuccess: setResults });
  const add = useAction("providers.add", {
    quiet: true,
    onSuccess: (saved) => {
      void client.invalidateQueries({ queryKey: ["providers.list"] });
      toast(t("{name} answered", { name: saved.name }));
      close();
    },
  });
  const busy = scan.isPending || add.isPending;
  const search = () => {
    if (busy) return;
    setResults(undefined);
    setChosen(undefined);
    setModel(undefined);
    add.reset();
    scan.mutate({});
  };

  return (
    <Dialog
      open
      width="sm"
      title={t("Find local model servers")}
      about={t(
        "Check the default addresses for Ollama and LM Studio on this computer. The check only asks for model lists.",
      )}
      onOpenChange={(open) => !open && !busy && close()}
      actions={
        <>
          <Button disabled={busy} onClick={close}>
            {t("Close")}
          </Button>
          <Button
            icon={RefreshCw}
            kind={chosen ? "plain" : "primary"}
            busy={scan.isPending}
            disabled={add.isPending}
            onClick={search}
          >
            {results || scan.error ? t("Check again") : t("Check local addresses")}
          </Button>
          {chosen && (
            <Button
              kind="primary"
              type="submit"
              form="local-server-model"
              busy={add.isPending}
              disabled={busy || !model || !name.trim() || add.error?.code === "uncertain"}
            >
              {t("Add and test")}
            </Button>
          )}
        </>
      }
    >
      <div className="flex flex-col gap-4">
        {scan.error && <ErrorNote error={scan.error} />}
        {results && !chosen && (
          <ul className="divide-y divide-line" aria-label={t("Local model servers")}>
            {results.map((server) => (
              <li key={server.base_url} className="flex flex-wrap items-start justify-between gap-2 py-3">
                <div className="min-w-0 flex-1 basis-44">
                  <p className="font-medium">{server.name}</p>
                  <p className="text-sm text-mute wrap-anywhere">{server.base_url}</p>
                  <p className="text-sm text-fg2">{serverStatus(server)}</p>
                </div>
                {server.models.length > 0 ? (
                  <Button
                    onClick={() => {
                      setChosen(server);
                      setModel(undefined);
                      setName(t("{name} server", { name: server.name }));
                    }}
                  >
                    {t("Choose a model from {name}", { name: server.name })}
                  </Button>
                ) : (
                  <Button onClick={() => manual(server)}>
                    {t("Enter details for {name}", { name: server.name })}
                  </Button>
                )}
              </li>
            ))}
          </ul>
        )}
        {chosen && (
          <form
            id="local-server-model"
            className="flex flex-col gap-4"
            onSubmit={(event) => {
              event.preventDefault();
              if (
                busy ||
                !model ||
                !name.trim() ||
                add.error?.code === "uncertain" ||
                !chosen.models.some((m) => m.id === model)
              )
                return;
              add.mutate({ name: name.trim(), base_url: chosen.base_url, test_model: model });
            }}
          >
            <div>
              <p className="font-medium">{chosen.name}</p>
              <p className="text-sm text-mute wrap-anywhere">{chosen.base_url}</p>
            </div>
            <Field label={t("Name")}>
              <Input
                autoFocus
                value={name}
                disabled={busy}
                maxLength={60}
                onChange={(event) => setName(event.target.value)}
              />
            </Field>
            <Field label={t("Model to test")}>
              <Select
                value={model}
                onChange={(value) => {
                  setModel(value);
                  add.reset();
                }}
                disabled={busy}
                options={chosen.models.map((m) => ({
                  value: m.id,
                  label: m.name === m.id ? m.id : `${m.name} (${m.id})`,
                }))}
              />
            </Field>
            <ScopeNote />
            {add.error && <ErrorNote error={add.error} />}
            <Button
              className="self-start"
              kind="ghost"
              disabled={busy}
              onClick={() => {
                setChosen(undefined);
                add.reset();
              }}
            >
              {t("Back to local servers")}
            </Button>
          </form>
        )}
      </div>
    </Dialog>
  );
}

function serverStatus(server: LocalServer) {
  switch (server.status) {
    case "key_required":
      return t("This address requires a key. Enter it in the server setup.");
    case "unavailable":
      return t("Start the server and check again, or enter a different address.");
    case "invalid_list":
      return t("The server did not return a model list. You can enter a model ID yourself.");
    case "available":
      return server.models.length
        ? t("Models available")
        : t("Download a model in the server app, then check again.");
  }
}
