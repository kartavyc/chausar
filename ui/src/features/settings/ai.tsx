import { usageAccounts } from "./usage-accounts";
import { SettingTarget } from "./target";
import { AutomaticReview } from "./automatic-review";
import { Plus, Search, UserRoundPlus } from "lucide-react";
import { useCallback, useEffect, useState } from "react";
import { type Provider, useAction, useHas, useOp, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { Link, usePlace } from "@/shell/router";
import { Button, ErrorNote, List, Load, Section, Spinner } from "@/kit";
import { CodexCopies } from "@/features/ai/codex-copies";
import { Backups } from "@/features/ai/backups";
import { ChatSummarySettings } from "@/features/ai/chat-summary-settings";
import { DefaultAccount } from "@/features/ai/default-account";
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
import { useMayConnectAI, useComputer } from "@/features/ai/where";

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
  const may = useMayConnectAI();
  const usage = useHas("usage.summary");
  const detect = useHas("providers.detect");
  const setup = useAccountSetup();
  const { query: parameters } = usePlace();
  const target = parameters.get("show");
  const renew = parameters.get("provider");
  const [added, setAdded] = useState<string>();
  const [pick, setPick] = useState<Provider>();
  const program = added ?? parameters.get("program");
  // A jump to a preference should not start discovery of local programs.
  const { query, list, looking, look, error } = useProviders(
    !!may && detect && !target && !renew && !program,
  );
  const [account, requestAccount] = useState(false);
  const pc = useComputer();
  const [more, setMore] = useState(false);
  const [adding, setAdding] = useState<true | LocalServerAddress>();
  const [finding, setFinding] = useState(false);
  const discover = useLocalServerDiscovery();
  const accounts = may && usage ? usageAccounts(list) : [];
  const mine = list.filter((p) => p.connected);
  const hasNamedCodex = mine.some((p) => p.custom && isCodexAccount(p));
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
              onPick={hasNamedCodex && isCodexAccount(p) ? setPick : undefined}
              usageLabel={accounts.find((a) => a.provider.id === p.id)?.label}
              promptCache
              plain={plain}
              renew={!!may && p.connected && p.id === renew}
              focus={
                may &&
                ((p.kind === "program" && p.id === program) ||
                  (held?.id === p.id && !held.active && held.section !== section(p)))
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
          {may && (
            <div className="flex flex-wrap items-center gap-2">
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
          {may && error && !query.error && <ErrorNote error={error} onRetry={look} />}
          {group(t("Finish signing in"), rows("unfinished"))}
          {group(hasNamedCodex ? t("Saved connections") : t("In use"), rows("saved"))}
          {may && pick && <DefaultAccount account={pick} list={list} close={() => setPick(undefined)} />}
          {may && (mine.length > 0 || target === "default-ai") && (
            <Usual
              key={workspace.id}
              list={mine}
              requested={target === "default-ai"}
              onPick={hasNamedCodex ? setPick : undefined}
            />
          )}
          {may && (
            <SettingTarget name="chat-summaries" className="empty:hidden">
              <ChatSummarySettings />
            </SettingTarget>
          )}
          <SettingTarget name="approval-review" className="mb-10 last:mb-0 empty:hidden">
            <AutomaticReview providers={list} />
          </SettingTarget>
          {group(t("Custom servers"), rows("server"))}
          {group(pc.on, rows("here"))}
          {group(t("With a key, paid for as it is used"), rows("key"), true)}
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
        </>
      )}
    </Load>
  );
}

/** What agents use when nothing else was chosen for them, and what to try when it fails. */
function Usual({
  list,
  requested,
  onPick,
}: {
  list: Provider[];
  requested: boolean;
  onPick?: (p: Provider) => void;
}) {
  const choices = useOp("providers.choices", {}, { topics: ["providers"] });
  const choose = useAction("providers.set_default", {
    quiet: true,
    onSuccess: () => choices.refetch(),
  });
  // With only one in use there was nothing to choose, so the engine names it on the AI itself.
  const now = choices.data?.default ?? { provider_id: list.find((p) => p.default)?.id };
  const ready = list.filter((p) => works(p) || (p.connected && p.id === now.provider_id));
  const spare = choices.data?.fallback ?? [];
  const others = ready.filter((p) => p.id !== now.provider_id && p.works_here !== false);
  if (choices.error) return <ErrorNote error={choices.error} onRetry={() => void choices.refetch()} />;
  if (!choices.data || (!ready.length && !spare.length))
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
          {ready.find((p) => p.id === now.provider_id && !works(p)) && (
            <p className="text-sm text-fg2" role="status">
              {t("The usual AI can’t work here. Check its connection and access, or choose another account.")}
            </p>
          )}
          <p className="text-sm text-fg2">
            {t("This choice applies across workspaces when no other AI is selected.")}
          </p>
          {choose.error && <ErrorNote error={choose.error} />}
          {ready.length > 0 && (
            <ModelPick
              disabled={choose.isPending}
              value={now}
              list={ready}
              accountDetails={!!onPick}
              onChange={(v) => {
                const account = ready.find((p) => p.id === v.provider_id);
                if (!account || !works(account)) return;
                if (onPick && account.id !== now.provider_id && isCodexAccount(account))
                  return onPick(account);
                choose.mutate({
                  id: account.id,
                  model: v.model ?? undefined,
                  effort: v.effort ?? undefined,
                });
              }}
            />
          )}
          {(others.length > 0 || spare.length > 0) && (
            <Backups list={list} saved={spare} primary={now.provider_id} settings={choices.data} />
          )}
        </div>
      </Section>
    </SettingTarget>
  );
}
