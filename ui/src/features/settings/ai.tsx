import { SettingTarget } from "./target";
import { AutomaticReview } from "./automatic-review";
import { Plus, Search, UserRoundPlus } from "lucide-react";
import { useQueryClient } from "@tanstack/react-query";
import { type FormEvent, useRef, useState } from "react";
import {
  type EngineError,
  type Provider,
  asError,
  useAction,
  useCall,
  useHas,
  useOp,
  useWorkspace,
} from "@/engine";
import { t } from "@/i18n";
import { Link, usePlace } from "@/shell/router";
import { Button, Dialog, Field, Input, List, Load, Section, Segmented, Spinner, toast } from "@/kit";
import { CodexCopies } from "@/features/ai/codex-copies";
import { Backups } from "@/features/ai/backups";
import { ChatSummarySettings } from "@/features/ai/chat-summary-settings";
import { AccountGuide } from "@/features/ai/account-guide";
import { works } from "@/features/ai/ask";
import { agreeTo } from "@/features/ai/connect";
import {
  LocalServerDiscovery,
  type LocalServerAddress,
  useLocalServerDiscovery,
} from "@/features/ai/local-server-discovery";
import { ModelPick } from "@/features/ai/model-pick";
import { ProviderRow } from "@/features/ai/provider-row";
import { useProviders } from "@/features/ai/use-providers";
import { AddAccount, ManualModel, ScopeNote, useAccountSetup } from "@/features/ai/accounts";
import { useMayConnectAI, useComputer } from "@/features/ai/where";
import { said } from "@/i18n/said";

/** Which AI Chausar may use, which one it uses, and what that has cost. */
export function Ai() {
  const workspace = useWorkspace();
  const may = useMayConnectAI();
  const usage = useHas("usage.summary");
  const setup = useAccountSetup();
  const { query: parameters } = usePlace();
  const target = parameters.get("show");
  const renew = parameters.get("provider");
  const program = parameters.get("program");
  // A jump to a preference should not start discovery of local programs.
  const { query, list, looking } = useProviders(!!may && !target && !renew && !program);
  const [account, requestAccount] = useState(false);
  const pc = useComputer();
  const [more, setMore] = useState(false);
  const [adding, setAdding] = useState<true | LocalServerAddress>();
  const [finding, setFinding] = useState(false);
  const discover = useLocalServerDiscovery();
  const mine = list.filter((p) => p.connected);
  const servers = list.filter((p) => !p.connected && p.custom && p.kind === "local");
  const here = list.filter(
    (p) => !p.connected && !servers.includes(p) && p.kind !== "api" && p.state !== "not_installed",
  );
  const keys = list.filter((p) => !p.connected && p.kind === "api");
  const absent = list.filter(
    (p) => !p.connected && !servers.includes(p) && p.kind !== "api" && p.state === "not_installed",
  );
  const codex = absent.find((p) => p.id === "codex" && !p.custom);
  const group = (title: string, some: Provider[], plain = false) =>
    some.length > 0 && (
      <Section title={title}>
        <List>
          {some.map((p) => (
            <ProviderRow
              key={p.id}
              p={p}
              promptCache
              plain={plain}
              renew={!!may && p.connected && p.id === renew}
              focus={!!may && p.kind === "program" && p.id === program}
            />
          ))}
        </List>
      </Section>
    );
  return (
    <Load query={query}>
      {() => (
        <>
          {may && (
            <div className="flex flex-wrap items-center gap-2">
              {setup && (
                <Button icon={UserRoundPlus} onClick={() => requestAccount(true)}>
                  {t("Add account")}
                </Button>
              )}
              {usage && (
                <Button asChild>
                  <Link to="/settings/usage">{t("AI usage")}</Link>
                </Button>
              )}
              <Button icon={Plus} onClick={() => setAdding(true)}>
                {t("Add your own")}
              </Button>
              {discover && (
                <Button icon={Search} onClick={() => setFinding(true)}>
                  {t("Find local model servers")}
                </Button>
              )}
            </div>
          )}
          {may && (
            <SettingTarget name="ai-accounts">
              <AccountGuide />
            </SettingTarget>
          )}
          {group(t("In use"), mine)}
          {may && (mine.length > 0 || target === "default-ai") && (
            <Usual list={mine} requested={target === "default-ai"} />
          )}
          {may && <ChatSummarySettings />}
          <AutomaticReview providers={list} />
          {group(t("Custom servers"), servers)}
          {group(pc.on, here)}
          {group(t("With a key, paid for as it is used"), keys, true)}
          {group(t("To install"), more ? absent : absent.filter((p) => p.id === program))}
          <div className="flex flex-wrap items-center gap-2">
            {may && !more && codex && <CodexCopies p={codex} />}
            {absent.length > 0 && !more && (
              <Button onClick={() => setMore(true)}>
                {t("Show {n} more to install", { n: absent.length })}
              </Button>
            )}

            {looking && (
              <span className="ml-1 flex items-center gap-2 text-sm text-mute" role="status">
                <Spinner /> {pc.looking}
              </span>
            )}
          </div>
          {may && account && setup && <AddAccount close={() => requestAccount(false)} />}
          {may && adding && (
            <AddOwn
              key={workspace.id}
              initial={adding === true ? undefined : adding}
              onClose={() => setAdding(undefined)}
            />
          )}
          {may && discover && finding && (
            <LocalServerDiscovery
              key={workspace.id}
              close={() => setFinding(false)}
              manual={(server) => {
                setFinding(false);
                setAdding(server);
              }}
            />
          )}
        </>
      )}
    </Load>
  );
}

/** What agents use when nothing else was chosen for them, and what to try when it fails. */
function Usual({ list, requested }: { list: Provider[]; requested: boolean }) {
  const choices = useOp("providers.choices", {}, { topics: ["providers"] });
  const choose = useAction("providers.set_default");
  // With only one in use there was nothing to choose, so the engine names it on the AI itself.
  const now = choices.data?.default ?? { provider_id: list.find((p) => p.default)?.id };
  const ready = list.filter((p) => works(p) || (p.connected && p.id === now.provider_id));
  const spare = choices.data?.fallback ?? [];
  const others = ready.filter((p) => p.id !== now.provider_id && p.works_here !== false);
  if (!choices.data || !ready.length)
    return requested && !choices.isPending ? (
      <SettingTarget name="default-ai" className="mb-10">
        <p className="text-fg2">{t("No default AI is available here. Review your connections first.")}</p>
        <Link className="text-accent-text underline" to="/settings/ai">
          {t("Connect an AI")}
        </Link>
      </SettingTarget>
    ) : null;
  return (
    <SettingTarget name="default-ai" className="mb-10">
      <Section title={t("What agents use")}>
        <div className="flex flex-col gap-4 pt-2">
          <ModelPick
            value={now}
            list={ready}
            onChange={(v) =>
              v.provider_id &&
              choose.mutate({
                id: v.provider_id,
                model: v.model ?? undefined,
                effort: v.effort ?? undefined,
              })
            }
          />
          {(others.length > 0 || spare.length > 0) && (
            <Backups list={list} saved={spare} primary={now.provider_id} />
          )}
        </div>
      </Section>
    </SettingTarget>
  );
}

function AddOwn({ onClose, initial }: { onClose: () => void; initial?: LocalServerAddress }) {
  const setup = useAccountSetup();
  const [model, setModel] = useState("");
  const [kind, setKind] = useState<"server" | "program">("server");
  const [name, setName] = useState(() => (initial ? t("{name} server", { name: initial.name }) : ""));
  const [where, setWhere] = useState(initial?.base_url ?? "");
  const keyField = useRef<HTMLInputElement>(null);
  const clearKey = () => {
    if (keyField.current) keyField.current.value = "";
  };
  const [sending, setSending] = useState(false);
  const [serverError, setServerError] = useState<EngineError>();
  const call = useCall();
  const client = useQueryClient();
  // It stays in the list either way. Only one that replied is said to work.
  const saved = (p: Provider) => {
    if (works(p)) toast(t("{name} answered", { name: p.name }));
    onClose();
  };
  const add = useAction("providers.add", {
    quiet: true,
    onSuccess: saved,
  });
  const busy = sending || add.isPending;
  const error = kind === "server" ? serverError : add.error;
  const submit = async (e: FormEvent) => {
    e.preventDefault();
    if (busy || !name.trim() || !where.trim()) return;
    if (kind === "server") {
      const key = keyField.current?.value.trim() || undefined;
      // Submit directly so the key is absent from React Query mutation history.
      clearKey();
      setSending(true);
      setServerError(undefined);
      try {
        const p = await call("providers.add", {
          name: name.trim(),
          base_url: where.trim(),
          key,
          manual_model: (setup && model.trim()) || undefined,
        });
        void client.invalidateQueries({ queryKey: ["providers.list"] });
        saved(p);
      } catch (err) {
        setServerError(asError(err));
      } finally {
        setSending(false);
      }
      return;
    }
    const [command, ...args] = where.trim().split(/\s+/);
    const input = { name: name.trim(), command, args };
    add.mutate(input, {
      // Where Chausar cannot hold the program in, nothing of it starts until this is read and agreed.
      onError: async (e) => {
        if (e.get("need") === "agreement" && (await agreeTo(input.name, e.message)))
          add.mutate({ ...input, agreed: true });
      },
    });
  };
  return (
    <Dialog
      open
      onOpenChange={(o) => !o && !busy && onClose()}
      title={t("Add your own AI")}
      width="sm"
      actions={
        <>
          <Button disabled={busy} onClick={onClose}>
            {t("Cancel")}
          </Button>
          <Button
            kind="primary"
            type="submit"
            form="own"
            busy={busy}
            why={(!name.trim() || !where.trim()) && t("Fill in both first")}
          >
            {t("Add and test")}
          </Button>
        </>
      }
    >
      <form id="own" onSubmit={submit} className="flex flex-col gap-4">
        <Segmented
          className="self-start"
          label={t("Kind")}
          value={kind}
          onChange={(v) => {
            if (v !== kind && !busy) {
              clearKey();
              setKind(v);
              setWhere("");
              setModel("");
              setServerError(undefined);
              add.reset();
            }
          }}
          options={[
            { value: "server", label: t("A server") },
            { value: "program", label: t("A program") },
          ]}
        />
        <Field label={t("Name")}>
          <Input
            autoFocus
            value={name}
            disabled={busy}
            maxLength={60}
            onChange={(e) => setName(e.target.value)}
          />
        </Field>
        <Field
          label={kind === "server" ? t("Address") : t("Command")}
          hint={
            kind === "server"
              ? t("It must speak OpenAI’s Chat Completions.")
              : t("It must speak the Agent Client Protocol.")
          }
          error={error && `${said(error.message)} ${said(error.recovery ?? "")}`}
        >
          <Input
            value={where}
            spellCheck={false}
            disabled={busy}
            placeholder={kind === "server" ? "https://example.com/v1" : "my-agent --acp"}
            onChange={(e) => {
              setWhere(e.target.value);
              setModel("");
              clearKey();
              setServerError(undefined);
            }}
          />
        </Field>
        {kind === "server" && setup && <ManualModel value={model} onChange={setModel} disabled={busy} />}
        {kind === "server" && (
          <Field label={t("Key")} optional>
            <Input type="password" autoComplete="off" spellCheck={false} ref={keyField} disabled={busy} />
          </Field>
        )}
        {kind === "server" && setup && <ScopeNote />}
      </form>
    </Dialog>
  );
}
