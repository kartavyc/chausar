import { FileJson, Globe2, LockKeyhole, Upload } from "lucide-react";
import { useLayoutEffect, useRef, useState } from "react";
import type { McpServer } from "@/contracts";
import { useCall, useCurrentServer, useHasAll, useOp, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { Button, Dialog, Field, Input, Segmented, Waiting } from "@/kit";
import { openPanel } from "@/shell/panel";
import { useOwner } from "@/shell/role";
import { maxPluginBytes, pluginPlan, type PluginPlan, type PluginProblem } from "./plugin-file";

export function ImportPlugin() {
  const owner = useOwner();
  const can = useHasAll(["mcp.list", "mcp.add", "mcp.test", "mcp.sign_in"]);
  const server = useCurrentServer();
  const workspace = useWorkspace();
  if (!owner || !can) return null;
  return <Entry key={JSON.stringify([server.id, workspace.id])} />;
}

function Entry() {
  const [open, setOpen] = useState(false);
  return (
    <>
      <Button size="sm" icon={FileJson} onClick={() => setOpen(true)}>
        {t("Import plugin")}
      </Button>
      {open && <Picker close={() => setOpen(false)} />}
    </>
  );
}

function problem(reason: PluginProblem) {
  switch (reason) {
    case "size":
      return t("Choose one plugin.json file up to 128 KB.");
    case "collection":
      return t("Choose a file with one web tool and no bundled skills.");
    case "local":
      return t("This file needs a local program. Chausar only imports web tools here.");
    case "address":
      return t("This address may be private. Choose a public HTTPS address without keys or account details.");
    case "access":
      return t(
        "This sign-in method needs manual setup. Check the provider’s instructions before adding a tool server.",
      );
    case "format":
      return t("This file does not describe a supported web tool. Choose its original plugin.json.");
  }
}

function Picker({ close }: { close: () => void }) {
  const [preview, setPreview] = useState<PluginPlan | PluginProblem>();
  const [reading, setReading] = useState(false);
  const input = useRef<HTMLInputElement>(null);
  const generation = useRef(0);
  async function read(files: FileList | null) {
    if (!files || !files.length) return;
    const file = files[0];
    const current = ++generation.current;
    setReading(false);
    if (files.length !== 1 || !file || file.size > maxPluginBytes) return setPreview("size");
    setReading(true);
    try {
      const raw = await file.text();
      if (generation.current === current) setPreview(pluginPlan(raw));
    } catch {
      if (generation.current === current) setPreview("format");
    } finally {
      if (generation.current === current) setReading(false);
    }
  }
  const previewing = typeof preview === "object";
  return (
    <Dialog
      open
      onOpenChange={(value) => !value && close()}
      title={previewing ? t("Review web tool") : t("Import plugin")}
    >
      {previewing ? (
        <Review plan={preview} close={close} reset={() => setPreview(undefined)} />
      ) : (
        <div className="space-y-4">
          <div
            onDragOver={(e) => e.preventDefault()}
            onDrop={(e) => {
              e.preventDefault();
              void read(e.dataTransfer.files);
            }}
            className="flex flex-col items-center gap-3 rounded-xl border border-dashed border-line-strong bg-hover px-4 py-7 text-center"
          >
            <FileJson aria-hidden size={32} className="text-fg2" />
            <p className="font-medium">{t("Drop an OpenBot plugin.json here")}</p>
            <p className="text-sm text-mute">{t("One web tool · 128 KB maximum")}</p>
            <input
              aria-label={t("Plugin file")}
              type="file"
              hidden
              accept="application/json,.json"
              ref={input}
              onChange={(e) => {
                void read(e.target.files);
                e.target.value = "";
              }}
            />
            <Button kind="primary" icon={Upload} onClick={() => input.current?.click()} busy={reading}>
              {t("Choose plugin file")}
            </Button>
          </div>
          {preview && (
            <p role="alert" className="text-fail">
              {problem(preview)}
            </p>
          )}
          <p className="text-fg2">
            {t(
              "Check the address before adding it. Chausar reads the file on this device and skips prompts, pictures and instructions.",
            )}
          </p>
        </div>
      )}
    </Dialog>
  );
}

function previous(servers: McpServer[], plan: PluginPlan) {
  return servers.find((s) => {
    if (s.state === "removed" || s.account_of || s.transport.kind !== "http") return false;
    try {
      return new URL(s.transport.url).href.replace(/\/+$/, "") === plan.url.replace(/\/+$/, "");
    } catch {
      return false;
    }
  });
}

function Review({ plan, close, reset }: { plan: PluginPlan; close: () => void; reset: () => void }) {
  const ws = useWorkspace();
  const list = useOp("mcp.list", {}, { topics: ["mcp_servers"] });
  const call = useCall();
  const [key, setKey] = useState(!plan.login && plan.fields.length > 0);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState(false);
  const [invalid, setInvalid] = useState(false);
  const live = useRef(false);
  const submitting = useRef(false);
  const inputs = useRef<(HTMLInputElement | null)[]>([]);
  useLayoutEffect(() => {
    live.current = true;
    return () => {
      live.current = false;
    };
  }, []);
  const existing = list.data && previous(list.data, plan);
  function open(id: string) {
    if (live.current) {
      close();
      openPanel("mcp", id);
    }
  }

  async function add() {
    if (submitting.current || !list.data || list.error || existing) return;
    if (key) {
      const missing = plan.fields.findIndex(
        (_, i) => !inputs.current[i]?.value.trim() || /[\r\n]/.test(inputs.current[i]?.value ?? ""),
      );
      if (missing >= 0) {
        inputs.current[missing]?.focus();
        setInvalid(true);
        return;
      }
    }
    submitting.current = true;
    setBusy(true);
    setError(false);
    setInvalid(false);
    try {
      const active = await call("mcp.list", {});
      if (!live.current) return;
      if (previous(active, plan)) {
        await list.refetch();
        return;
      }
      // Read private fields only at the explicit save. Keep values out of
      // React state, query caches, history, diagnostics and failed retries.
      const headers: Record<string, string> = {};
      if (key) {
        for (const [i, field] of plan.fields.entries()) {
          const el = inputs.current[i];
          const raw = el?.value.trim() ?? "";
          const value = field.bearer ? raw.replace(/^Bearer(?:\s+|$)/i, "") : raw;
          if (!el || !value) {
            setInvalid(true);
            return;
          }
          headers[field.header] = (field.bearer ? "Bearer " : "") + value;
          el.value = "";
        }
      }
      const saved = await call("mcp.add", {
        origin: "import:plugin",
        name: plan.host,
        transport: { kind: "http", url: plan.url, headers },
      });
      open(saved.id);
    } catch {
      if (live.current) {
        setError(true);
        void list.refetch();
      }
    } finally {
      submitting.current = false;
      if (live.current) setBusy(false);
    }
  }
  return (
    <div className="space-y-4">
      <div className="flex items-center gap-3 rounded-xl border border-line bg-hover p-4">
        <span className="rounded-lg border border-line bg-surface p-2.5">
          <Globe2 aria-hidden size={22} />
        </span>
        <div className="min-w-0">
          <p className="break-all text-base font-semibold" dir="ltr">
            {plan.host}
          </p>
          <p className="mt-1 break-all text-sm text-fg2" dir="ltr">
            {plan.url}
          </p>
        </div>
      </div>
      <p className="break-words font-medium">{t("Workspace · {name}", { name: ws.name })}</p>
      {list.error ? (
        <div role="alert" className="space-y-2">
          <p>{t("Could not check your existing connections.")}</p>
          <Button onClick={() => void list.refetch()}>{t("Try again")}</Button>
        </div>
      ) : !list.data ? (
        <Waiting />
      ) : existing ? (
        <div className="space-y-3">
          <p>{t("This address is already here. Its account and permissions will stay as they are.")}</p>
          <Button kind="primary" onClick={() => open(existing.id)}>
            {t("Open existing tool")}
          </Button>
        </div>
      ) : (
        <>
          {plan.login && plan.fields.length > 0 && (
            <div className="space-y-1.5">
              <p className="text-sm text-fg2">{t("How you’ll connect")}</p>
              <Segmented<"web" | "key">
                label={t("How you’ll connect")}
                value={key ? "key" : "web"}
                onChange={(v) => {
                  setKey(v === "key");
                  setInvalid(false);
                }}
                options={[
                  { value: "web", label: t("Browser sign-in"), disabled: busy },
                  { value: "key", label: t("Access key"), disabled: busy },
                ]}
              />
            </div>
          )}
          {key ? (
            <div className="space-y-2">
              <p>
                {t("Enter a key issued by this provider only. Chausar keeps private values in the vault.")}
              </p>
              {plan.fields.map(({ header, bearer }, i) => (
                <Field key={header} label={bearer ? t("Bearer token") : header}>
                  <Input
                    type="password"
                    ref={(el) => {
                      inputs.current[i] = el;
                    }}
                    autoComplete="new-password"
                    disabled={busy}
                    spellCheck={false}
                  />
                </Field>
              ))}
              {invalid && (
                <p role="alert" className="text-fail">
                  {t("Fill in each private field.")}
                </p>
              )}
            </div>
          ) : (
            <p>
              {plan.login
                ? t("After adding, choose Sign in. The service may need extra setup.")
                : t("Choose Check after adding to see available tools and any sign-in requirements.")}
            </p>
          )}
          <div className="flex gap-2 rounded-lg border border-line p-3 text-sm text-fg2">
            <LockKeyhole size={16} className="mt-0.5 shrink-0" aria-hidden />
            <p>
              {t(
                "Only add an address you trust. Check it against the provider’s website. Tools can receive workspace data when used.",
              )}
            </p>
          </div>
          {error && (
            <p role="alert" className="text-fail">
              {t("Could not confirm the addition. Check Connections before trying again.")}
            </p>
          )}
        </>
      )}
      <div className="flex flex-wrap items-center justify-between gap-2">
        <Button disabled={busy} onClick={reset}>
          {t("Choose another file")}
        </Button>
        {!existing && (
          <Button kind="primary" disabled={!list.data || !!list.error} busy={busy} onClick={() => void add()}>
            {t("Add to workspace")}
          </Button>
        )}
      </div>
    </div>
  );
}
