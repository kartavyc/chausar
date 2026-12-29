import { ChevronDown, ChevronUp, RefreshCw } from "lucide-react";
import { useState } from "react";
import { type Provider, useAction, useHas, useOp } from "@/engine";
import { useAsking, works } from "@/features/ai/ask";
import { useCodexStatus } from "@/features/ai/codex-copies";
import { nextFor } from "@/features/ai/next";
import { ProviderRow } from "@/features/ai/provider-row";
import { useProviders } from "@/features/ai/use-providers";
import { useComputer } from "@/features/ai/where";
import { t, tn } from "@/i18n";
import { Button, ErrorNote, List, Section, Spinner } from "@/kit";
import { useMay } from "@/shell/role";
import { listedModel, offersAcpModels, offersZenFree } from "./opencode";
import { hasRoute } from "./route";

/** First launch and Home offer the same real connections, including a way to finish a failed attempt. */
export function Choices({
  onReady,
  checkOnOpen = true,
  firstSetup = false,
}: {
  onReady?: () => void;
  checkOnOpen?: boolean;
  firstSetup?: boolean;
}) {
  const { error, list, looking, look, query } = useProviders(checkOnOpen);
  const hasDetect = useHas("providers.detect");
  const mayDetect = useMay("providers.detect");
  const canCheck = hasDetect && mayDetect;
  const [more, setMore] = useState(false);
  const [allKeys, showKeys] = useState(false);
  const [checked, setChecked] = useState(false);
  const busy = Object.values(useAsking()).some(Boolean);
  const pc = useComputer();
  const codex = firstSetup && list.find((p) => p.id === "codex" && !p.custom);
  const mayConnect = useMay("providers.connect");
  const ready = (p: Provider) => {
    if (works(p) && (!firstSetup || p.default)) onReady?.();
  };
  const managed = useCodexStatus(!!codex && mayConnect);
  const managedCodex = managed.available && managed.query.data && codex;
  // Keep the managed row in place while a release is checked, downloaded and selected.
  const other = managedCodex ? list.filter((p) => p.id !== managedCodex.id) : list;
  const here = other
    .filter((p) => p.kind !== "api" && p.state !== "not_installed")
    .sort((a, b) => Number(offersZenFree(b)) - Number(offersZenFree(a)));
  const installed = here.length > 0 || (managedCodex && managedCodex.state !== "not_installed");
  // New rows begin as not_installed with no action. Offer real setup steps as
  // they arrive, even if another provider has yet to answer.
  const keys = list.filter((p) => p.kind === "api" && p.state !== "not_installed");
  const starters = keys.filter((p) => p.connected || p.custom || p.id === "openai" || p.id === "anthropic");
  const extraKeys = firstSetup && starters.length > 0 ? keys.filter((p) => !starters.includes(p)) : [];
  const absent = other.filter(
    (p) => p.kind !== "api" && p.state === "not_installed" && p.fix?.kind === "install",
  );
  const offered = installed ? [] : absent.slice(0, 2);
  const rest = absent.slice(offered.length);
  const plans = offered.every((p) => p.kind === "program");
  const rows = (some: Provider[], { main = false, plain = false } = {}) => (
    <List>
      {some.map((p, i) => (
        <ProviderRow
          key={p.id}
          p={p}
          plain={plain}
          main={
            !firstSetup && main && !busy && i === 0 && !p.before_connect && !p.note && nextFor(p) !== null
          }
          onReady={ready}
        />
      ))}
    </List>
  );
  const refresh = !checkOnOpen && canCheck && (
    <Button
      icon={RefreshCw}
      size="sm"
      kind="ghost"
      className="-mx-2 self-start"
      onClick={() => {
        setChecked(true);
        look();
      }}
      busy={looking}
    >
      {t("Check other AI options")}
    </Button>
  );
  return (
    <div className="flex min-w-0 flex-col gap-4">
      {firstSetup && mayConnect && !error && !busy && <FinishChoice list={list} />}
      {error ? (
        <ErrorNote
          error={error}
          onRetry={query?.error ? () => void query.refetch() : canCheck ? look : undefined}
        />
      ) : (
        (checkOnOpen || checked || looking) && (
          <p className="flex items-center gap-2 text-fg2" role="status">
            {looking ? (
              <>
                <Spinner /> {pc.looking}
              </>
            ) : !installed ? (
              pc.none
            ) : here.some(offersZenFree) ? (
              t("Choose an OpenCode Zen model without an API key, or use another AI.")
            ) : (
              t("Use one you already have, or add a key. You can change it at any time.")
            )}
          </p>
        )
      )}
      {!here.length && refresh}
      {here.length > 0 && (
        <Section className="mb-0! [&>header]:flex-wrap [&>header]:gap-y-1" title={pc.on} aside={refresh}>
          {rows(here, { main: true })}
        </Section>
      )}
      {managedCodex && (
        <Section className="mb-0!" title={t("Codex on this Mac")}>
          <List>
            <ProviderRow p={managedCodex} setupCodex onReady={ready} />
          </List>
        </Section>
      )}
      {offered.length > 0 && (
        <Section
          className="mb-0!"
          title={plans ? t("Install an app to use your plan or key") : t("To install")}
        >
          {rows(offered, { main: true, plain: plans })}
        </Section>
      )}
      {keys.length > 0 && (
        <Section className="mb-0!" title={t("Pay as you go with a key")}>
          {rows(extraKeys.length ? starters : keys, { plain: true })}
          {extraKeys.length > 0 && (
            <Button
              icon={allKeys ? ChevronUp : ChevronDown}
              kind="ghost"
              size="sm"
              className="-ml-2"
              aria-expanded={allKeys}
              onClick={() => showKeys(!allKeys)}
            >
              {allKeys
                ? t("Show fewer key providers")
                : tn(extraKeys.length, "Show 1 more key provider", "Show {n} more key providers")}
            </Button>
          )}
          {allKeys && extraKeys.length > 0 && rows(extraKeys, { plain: true })}
        </Section>
      )}
      {rest.length > 0 && (
        <div>
          <Button
            kind="ghost"
            icon={more ? ChevronUp : ChevronDown}
            size="sm"
            className="-ml-2"
            aria-expanded={more}
            onClick={() => setMore(!more)}
          >
            {more ? t("Show less") : t("Show {n} more to install", { n: rest.length })}
          </Button>
          {more && rows(rest)}
        </div>
      )}
    </div>
  );
}

// A second working account need not be the default. Surface the choice here
// instead of quietly replacing the first account or repeating a paid test.
function FinishChoice({ list }: { list: Provider[] }) {
  const choose = useAction("providers.set_default", { quiet: true });
  const hasDefault = useHas("providers.set_default");
  const may = useMay("providers.set_default");
  const usual = list.find((p) => p.default);
  const check = usual && usual.connected && usual.state === "ready" && !!usual.answered_at;
  const choices = useOp("providers.choices", {}, { enabled: !!check });
  const saved = choices.data?.default;
  const alternatives = list.filter(
    (p) => works(p) && !p.default && hasRoute(p) && (p.custom || p.kind !== "local"),
  );
  if (!hasDefault || !may) return null;
  if (check && choices.error)
    return <ErrorNote error={choices.error} onRetry={() => void choices.refetch()} />;
  const confirmed = check && !choices.isPending && !choices.isFetching;
  const catalog = confirmed && offersAcpModels(usual);
  const missing = confirmed && !hasRoute(usual, saved);
  const model = catalog && !missing && listedModel(usual, saved?.model);
  if (!missing && !model && !alternatives.length) return null;
  return (
    <div className="grid gap-2 text-sm text-fg2">
      {usual && (model || missing) && (
        <p role="status" className="wrap-anywhere">
          {model
            ? t("Saved choice · {name} · {model}", { name: usual.name, model: model.id })
            : catalog
              ? t("Choose a model for {name} before starting a chat.", { name: usual.name })
              : t("Check the usual model for {name} in AI settings before starting a chat.", {
                  name: usual.name,
                })}
        </p>
      )}
      {alternatives.length > 0 && (
        <>
          <p>
            {t("Choose which account agents use by default across workspaces. This won’t send another test.")}
          </p>
          <div className="flex flex-wrap gap-2">
            {alternatives.map((p) => (
              <Button
                key={p.id}
                className="h-auto! max-w-full py-1.5 whitespace-normal! wrap-anywhere"
                disabled={choose.isPending}
                onClick={() => choose.mutate({ id: p.id })}
              >
                {t("Use {name} by default", { name: p.name })}
              </Button>
            ))}
          </div>
          {choose.error && <ErrorNote error={choose.error} />}
        </>
      )}
    </div>
  );
}
