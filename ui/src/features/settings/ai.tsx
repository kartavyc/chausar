import { usageAccounts } from "./usage-accounts";
import { AiProgramChecks } from "./ai-parity-panel";
import { SettingTarget } from "./target";
import { AutomaticReview } from "./automatic-review";
import { Plus, Search, UserRoundPlus } from "lucide-react";
import { useCallback, useEffect, useState } from "react";
import { type Provider, useCurrentServer, useHas, useOp, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { Link, usePlace } from "@/shell/router";
import { Button, ErrorNote, List, Load, Menu, Section } from "@/kit";
import { CodexCopies } from "@/features/ai/codex-copies";
import { Backups } from "@/features/ai/backups";
import { ChatSummarySettings } from "@/features/ai/chat-summary-settings";
import { DefaultAccount, useDefaultChoice } from "@/features/ai/default-account";
import { isCodexAccount } from "@/features/ai/plan-credits";
import { AccountGuide } from "@/features/ai/account-guide";
import { works } from "@/features/ai/ask";
import { AcpRegistry } from "@/features/ai/acp-registry";
import { AddOwn } from "@/features/ai/add-own";
import {
  LocalServerDiscovery,
  type LocalServerAddress,
  useLocalServerDiscovery,
} from "@/features/ai/local-server-discovery";
import { ModelPick } from "@/features/ai/model-pick";
import { ProviderRow } from "@/features/ai/provider-row";
import { useProviders } from "@/features/ai/use-providers";
import { AddAccount, useAccountSetup } from "@/features/ai/accounts";
import { useBusinessName, useMayConnectAI, useComputer } from "@/features/ai/where";

import { choiceLabels } from "@/features/ai/catalogue";
import { hasRoute } from "@/features/start/route";
import { planName } from "@/features/start/plan-picker";

function section(p: Provider) {
  if (p.custom && isCodexAccount(p) && p.state === "needs_sign_in" && !p.answered_at) return "unfinished";
  if (p.connected) return "saved";
  if (p.kind === "api") return "key";
  if (p.kind === "local" && p.custom) return "server";
  return p.state === "not_installed" ? "install" : "here";
}

/** Which AI Chausar may use, which one it uses, and what that has cost. */
export function Ai() {
  const workspace = useWorkspace();
  const server = useCurrentServer();
  return <Connections key={JSON.stringify([server.id, server.url, server.login?.key, workspace.id])} />;
}

function Connections() {
  const workspace = useWorkspace();
  const business = useBusinessName();
  const may = useMayConnectAI();
  const usage = useHas("usage.summary");
  const canChoose = useHas("providers.set_default");
  const setup = useAccountSetup();
  const { query: parameters } = usePlace();
  const target = parameters.get("show");
  const renew = parameters.get("provider");
  const [added, setAdded] = useState<string>();
  const [pick, setPick] = useState<Provider>();
  const program = added ?? parameters.get("program");
  const reveal = (id: string) => {
    setAdded(id);
    // An already highlighted row may be off screen again.
    if (program === id) document.getElementById("connection-" + id)?.focus();
  };
  // Opening settings reads saved connections. Each check targets one account.
  const { query, list } = useProviders();
  const names = choiceLabels(list);
  // Disambiguate before filtering by access or status. Keep raw names for
  // program disclosures and identity checks against the engine.
  const display = list.map((p) => ({ ...p, name: names.get(p.id)! }));
  const pickAccount = (p: Provider) => setPick(display.find((item) => item.id === p.id));
  const [account, requestAccount] = useState(false);
  const pc = useComputer();
  const [more, setMore] = useState(false);
  const [adding, setAdding] = useState<true | LocalServerAddress>();
  const [finding, setFinding] = useState(false);
  const discover = useLocalServerDiscovery();
  const accounts = may && usage ? usageAccounts(list) : [];
  const mine = display.filter((p) => p.connected);
  // Some programs become connected as soon as sign-in starts. Moving the
  // row then would discard the browser code, cancel button and progress.
  // Pin only the section. Every fact and permission still comes from list.
  const [pin, setPin] = useState<{
    id: string;
    workspace: string;
    section: ReturnType<typeof section>;
    active: boolean;
  }>();
  const onSetup = useCallback(
    (p: Provider | null) => {
      setPin((prior) =>
        p
          ? { id: p.id, workspace: workspace.id, section: section(p), active: true }
          : prior && { ...prior, active: false },
      );
    },
    [workspace.id],
  );
  // A move removes the dialog's original focus target. Focus its replacement
  // once, without pulling the owner back on later connection updates.
  const held = pin?.workspace === workspace.id ? pin : undefined;
  useEffect(() => {
    if (!pin || pin.active) return;
    // Briefly highlight the moved row so it is easy to find in its new section.
    const timer = setTimeout(() => setPin(undefined), 1500);
    return () => clearTimeout(timer);
  }, [pin]);
  const rows = (group: ReturnType<typeof section>) =>
    list.filter((p) => (held?.active && held.id === p.id ? held.section : section(p)) === group);
  const absent = rows("install");
  const hidden = absent.filter((p) => p.id !== program);
  const codex = absent.find((p) => p.id === "codex" && !p.custom);
  const group = (title: string, some: Provider[], plain = false) =>
    some.length > 0 && (
      <Section title={title}>
        <List>
          {some.map((p) => (
            <ProviderRow
              key={JSON.stringify([workspace.id, p.id])}
              p={p}
              onSetup={onSetup}
              onPick={canChoose ? pickAccount : undefined}
              label={names.get(p.id)}
              business={business}
              usageLabel={accounts.find((a) => a.provider.id === p.id)?.label}
              settings
              plain={plain}
              renew={!!may && p.connected && p.id === renew}
              focus={
                may &&
                (p.id === program || (held?.id === p.id && !held.active && held.section !== section(p)))
              }
            />
          ))}
        </List>
      </Section>
    );
  if (query.error) return <ErrorNote error={query.error} onRetry={() => void query.refetch()} />;
  return (
    <Load query={query}>
      {() => (
        <>
          {may && pick && (
            <DefaultAccount
              account={pick}
              list={display}
              refreshing={query.isFetching}
              close={() => setPick(undefined)}
            />
          )}
          {may && !mine.length && target !== "default-ai" && (
            <div className="mb-4 space-y-1 wrap-anywhere">
              <h2 className="font-semibold">{t("Connect an AI")}</h2>
              <p className="text-sm text-fg2">
                {t(
                  "Choose a program or an API key for {workspace}. Check the sign-in and cost before you connect.",
                  { workspace: business },
                )}
              </p>
            </div>
          )}
          {may && (mine.length > 0 || target === "default-ai") && (
            <Usual
              list={mine}
              reveal={reveal}
              refreshing={query.isFetching}
              onPick={canChoose ? setPick : undefined}
              business={business}
            />
          )}
          {may && (
            <div className="flex flex-wrap items-center gap-2">
              {list.length > 0 && (
                <Menu
                  align="start"
                  label={t("Find a connection")}
                  trigger={
                    <Button kind={mine.length ? "plain" : "primary"} icon={Search}>
                      {t("Find a connection")}
                    </Button>
                  }
                  items={list.map((p) => ({
                    label: names.get(p.id)!,
                    hint: p.connected
                      ? p.state === "ready"
                        ? (p.account ?? undefined)
                        : undefined
                      : planName(p),
                    onSelect: () => reveal(p.id),
                  }))}
                />
              )}
              {setup && (
                <Button
                  icon={UserRoundPlus}
                  onClick={() => {
                    setAdded(undefined);
                    requestAccount(true);
                  }}
                >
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
              <AcpRegistry key={workspace.id} />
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

          {group(t("Finish signing in"), rows("unfinished"))}
          {group(t("Saved connections"), rows("saved"))}
          {group(t("Custom servers"), rows("server"))}
          {group(pc.on, rows("here"))}
          {group(t("With a key, paid for as it is used"), rows("key"), true)}
          {group(t("To install"), more ? absent : absent.filter((p) => p.id === program))}
          <div className="mb-6 flex flex-wrap items-center gap-2">
            {may && !more && codex && codex.id !== program && <CodexCopies p={codex} />}
            {hidden.length > 0 && !more && (
              <Button onClick={() => setMore(true)}>
                {t("Show {n} more to install", { n: hidden.length })}
              </Button>
            )}
          </div>
          {may && (
            <SettingTarget name="chat-summaries" className="empty:hidden">
              <ChatSummarySettings />
            </SettingTarget>
          )}
          <SettingTarget name="approval-review" className="mb-10 last:mb-0 empty:hidden">
            <AutomaticReview providers={list} />
          </SettingTarget>
          {may && account && setup && (
            <AddAccount
              key={`add-account:${workspace.id}`}
              list={list}
              onAdded={setAdded}
              close={() => requestAccount(false)}
            />
          )}
          {may && adding && (
            <AddOwn
              key={`add-own:${workspace.id}`}
              initial={adding === true ? undefined : adding}
              onAdded={setAdded}
              onClose={() => setAdding(undefined)}
            />
          )}
          {may && discover && finding && (
            <LocalServerDiscovery
              key={`local-server-discovery:${workspace.id}`}
              close={() => setFinding(false)}
              manual={(server) => {
                setFinding(false);
                setAdding(server);
              }}
            />
          )}
          {may && pc.here && <AiProgramChecks />}
        </>
      )}
    </Load>
  );
}

/** What agents use when nothing else was chosen for them, and what to try when it fails. */
function Usual({
  list,
  reveal,
  refreshing,
  business,
  onPick,
}: {
  list: Provider[];
  reveal: (id: string) => void;
  refreshing: boolean;
  business: string;
  onPick?: (p: Provider) => void;
}) {
  const choices = useOp("providers.choices", {}, { topics: ["providers"] });
  const rule = useOp("agents.required_ai", {}, { topics: ["agents", "workspaces"] });
  const choose = useDefaultChoice();
  const marked = list.find((p) => p.default);
  const now = choices.data?.default ?? { provider_id: marked?.id };
  const current = list.find((p) => p.id === now.provider_id);
  const ready = list.filter((p) => works(p) || p === current);
  const spare = choices.data?.fallback ?? [];
  const busy = choose.pending || refreshing || choices.isFetching;
  if (choices.error) return <ErrorNote error={choices.error} onRetry={() => void choices.refetch()} />;
  if (!choices.data) return null;
  // Never substitute the first usable account when these two reads disagree.
  if (now.provider_id && (!current || current !== marked || (!choices.data.default && list.length !== 1)))
    return (
      <div className="mb-4 space-y-2">
        <p role="alert">{t("The usual AI changed. Check the account before choosing again.")}</p>
        <Button busy={busy} onClick={choose.refresh}>
          {t("Check again")}
        </Button>
      </div>
    );
  const available = current && works(current);
  const route = available && hasRoute(current, now);
  return (
    <SettingTarget name="default-ai" className="mb-6">
      <Section title={t("What agents use")}>
        <div className="flex flex-col gap-3 pt-2 text-sm wrap-anywhere">
          <div className="flex flex-wrap items-center justify-between gap-2">
            <p className="font-medium">{t("Workspace: {name}", { name: business })}</p>
            {route && !busy && (
              <Button asChild size="sm">
                <Link to="/chat/new">{t("Start a chat")}</Link>
              </Button>
            )}
          </div>
          {rule.error ? (
            <ErrorNote error={rule.error} onRetry={() => void rule.refetch()} />
          ) : (
            rule.data?.choice && (
              <Link className="text-accent-text underline" to="/settings/ai-recipients">
                {t("A server rule overrides the default for agents. See which account they use.")}
              </Link>
            )
          )}
          {!current ? (
            <p role="status">
              {ready.length
                ? t("No AI is chosen.")
                : t("No default AI is available here. Review your connections first.")}
            </p>
          ) : !available ? (
            <p role="status">
              {t("The usual AI can’t work here. Check its connection and access, or choose another account.")}{" "}
              <button type="button" className="text-accent-text underline" onClick={() => reveal(current.id)}>
                {t("Review {name}", { name: current.name })}
              </button>
            </p>
          ) : (
            !route && (
              <p role="status">
                {t("Check the usual model for {name} in AI settings before starting a chat.", {
                  name: current.name,
                })}
              </p>
            )
          )}
          {choose.error}
          {ready.length > 0 && (
            <>
              <ModelPick
                disabled={busy || !onPick}
                value={now}
                list={ready}
                accountDetails
                onChange={(v) => {
                  const account = ready.find((p) => p.id === v.provider_id);
                  if (!account || !works(account) || !onPick) return;
                  // Let the select finish its Enter key and return focus before
                  // mounting the dialog, whose first control is Close.
                  if (account !== current) return requestAnimationFrame(() => onPick(account));
                  if (hasRoute(account, v)) choose.submit(account, v);
                }}
              />
              <p className="text-fg2">
                {t("This choice applies across workspaces when no other AI is selected.")}
              </p>
            </>
          )}
          {(ready.some((p) => p !== current) || spare.length > 0) && (
            <Backups list={list} saved={spare} primary={now.provider_id} settings={choices.data} />
          )}
        </div>
      </Section>
    </SettingTarget>
  );
}
