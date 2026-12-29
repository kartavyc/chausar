import { useQueryClient } from "@tanstack/react-query";
import { useLayoutEffect, useRef, useState } from "react";
import { asError, type Provider, useCall, useCurrentServer, useHas, useOp, useWorkspace } from "@/engine";
import { impact } from "@/features/ai/continuity";
import { t } from "@/i18n";
import { Button, Dialog, Field, Input, Select } from "@/kit";
import { useMay } from "@/shell/role";

export const isGo = (p: Provider) => p.id === "opencode-go" && p.kind === "api" && !p.custom;
const operation = "providers.connect_opencode_go";

export function OpenCodeGoKey({
  disabled,
  onCheck,
  ready,
}: {
  disabled: boolean;
  onCheck: () => void;
  ready?: (p: Provider) => void;
}) {
  const go = useOp("providers.list", {}).data?.find(isGo);
  const [open, show] = useState(false);
  const has = useHas(operation);
  const may = useMay(operation);
  return (
    <>
      {has && may && go?.work_revision && (!go.connected || go.works_here) && (
        <>
          <Button disabled={disabled} aria-haspopup="dialog" onClick={() => show(true)}>
            {go.connected ? t("Change the OpenCode Go key") : t("Connect OpenCode Go with a key")}
          </Button>
          {open && (
            <GoDialog
              p={go}
              close={() => show(false)}
              ready={(p) => {
                show(false);
                ready?.(p);
              }}
            />
          )}
        </>
      )}
      <Button disabled={disabled} onClick={onCheck} aria-haspopup="dialog">
        {t("Check OpenCode models")}
      </Button>
    </>
  );
}

export function GoDialog({
  p,
  close,
  ready,
  test = false,
}: {
  p: Provider;
  close: () => void;
  ready: (p: Provider) => void;
  test?: boolean;
}) {
  const ws = useWorkspace();
  const { url } = useCurrentServer();
  const client = useQueryClient();
  const call = useCall();
  const key = useRef<HTMLInputElement>(null);
  const active = useRef<AbortController>(null);
  const [opened] = useState({ ws: ws.id, url, revision: p.work_revision });
  const stale =
    !opened.revision || opened.revision !== p.work_revision || opened.ws !== ws.id || opened.url !== url;
  const [model, select] = useState(p.manual_model ?? "kimi-k3");
  const [entered, setEntered] = useState(false);
  const [pending, setPending] = useState(false);
  const [error, fail] = useState("");
  const accounts = useOp("providers.list", {}).data;
  const canKeepUsual = !p.default && accounts?.some((other) => other.connected && !isGo(other));
  const [usual, setUsual] = useState(!canKeepUsual);
  useLayoutEffect(() => {
    const controller = new AbortController();
    active.current = controller;
    return () => controller.abort();
  }, [call]);
  const submit = async () => {
    const signal = active.current?.signal;
    const value = key.current?.value.trim();
    if (!signal || signal.aborted || stale || !opened.revision || pending || (!test && !value)) return;
    // Never put the credential in component state, query keys, mutation history or errors.
    if (key.current) key.current.value = "";
    setEntered(false);
    fail("");
    setPending(true);
    try {
      const result = await call(
        operation,
        {
          agreed: true,
          reviewed: opened.revision,
          model,
          ...(test ? {} : { key: value }),
          use_as_default: usual,
        },
        signal,
      );
      if (signal.aborted) return;
      if (
        !isGo(result) ||
        !result.connected ||
        !result.works_here ||
        !result.answered_at ||
        result.state !== "ready" ||
        result.manual_model !== model ||
        (usual && !result.default)
      ) {
        fail(t("This connection changed. Close this window and open the account again."));
        return;
      }
      ready(result);
    } catch (e) {
      if (signal.aborted) return;
      const code = asError(e).code;
      fail(
        code === "uncertain"
          ? t("The test may have used your plan. Check OpenCode usage before trying again.")
          : code === "conflict"
            ? t("Check the selected model and reopen the connection before trying again.")
            : t("OpenCode Go did not confirm the test. Check your key, plan and connection, then try again."),
      );
    } finally {
      if (!signal.aborted) setPending(false);
      void client.invalidateQueries({ queryKey: ["providers.list"] });
      void client.invalidateQueries({ queryKey: ["providers.choices"] });
    }
  };
  return (
    <Dialog
      open
      width="sm"
      title={test ? t("Test OpenCode Go") : t("Connect OpenCode Go")}
      onOpenChange={(open) => !open && !pending && close()}
      actions={
        <>
          <Button disabled={pending} onClick={close}>
            {t("Cancel")}
          </Button>
          <Button
            kind="primary"
            busy={pending}
            disabled={stale || (!test && !entered)}
            onClick={() => void submit()}
          >
            {test ? t("Test it") : usual ? t("Test and use by default") : t("Test and save key")}
          </Button>
        </>
      }
    >
      {stale ? (
        <p role="alert">{t("This connection changed. Close this window and open the account again.")}</p>
      ) : (
        <div className="flex flex-col gap-3 text-sm">
          <p>
            {t(
              "Chausar sends one short test to opencode.ai. This uses your Go plan and may cost money. Your OpenCode app and its sign-in stay separate.",
            )}
          </p>
          {!test && (
            <>
              <Button asChild className="self-start">
                <a href="https://opencode.ai/console" target="_blank" rel="noreferrer">
                  {t("Get a key from OpenCode Console")}
                </a>
              </Button>
              <Field
                label={t("OpenCode Go API key")}
                hint={t("Kept encrypted where Chausar runs, and never shown again.")}
              >
                <Input
                  type="password"
                  ref={key}
                  spellCheck={false}
                  autoComplete="off"
                  autoCapitalize="none"
                  maxLength={4096}
                  disabled={pending}
                  onChange={(e) => setEntered(!!e.target.value.trim())}
                />
              </Field>
            </>
          )}
          <Field label={t("Model")}>
            <Select
              value={model}
              disabled={pending || test}
              onChange={select}
              options={[
                { value: "kimi-k3", label: "Kimi K3" },
                { value: "glm-5.3-flash", label: "GLM-5.3 Flash" },
                { value: "qwen3.8-flash", label: "Qwen3.8 Flash" },
              ]}
            />
          </Field>
          {!test && (
            <>
              <p>
                {t(
                  "After a successful test, only {name} can use this key, including its teammates and agents.",
                  { name: ws.name },
                )}
              </p>
              {p.connected && (
                <p>
                  {impact(p, "login")}{" "}
                  {t("Saving replaces the old key and removes access for other businesses.")}
                </p>
              )}
              {canKeepUsual && (
                <label className="flex items-start gap-2">
                  <input
                    className="mt-1 accent-accent"
                    type="checkbox"
                    checked={usual}
                    disabled={pending}
                    onChange={(e) => setUsual(e.target.checked)}
                  />
                  {t("Make this the usual AI after the test")}
                </label>
              )}
            </>
          )}
          {error && (
            <p role="alert" className="text-fail">
              {error}
            </p>
          )}
        </div>
      )}
    </Dialog>
  );
}
