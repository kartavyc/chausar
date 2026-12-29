import { ChevronDown, ChevronUp, RefreshCw } from "lucide-react";
import { type ReactNode, useState } from "react";
import { type Provider, useAction, useHas, useOp } from "@/engine";
import { useAsking, works } from "@/features/ai/ask";
import { useCodexStatus } from "@/features/ai/codex-copies";
import { costWords, nextFor } from "@/features/ai/next";
import { ProviderRow } from "@/features/ai/provider-row";
import { useProviders } from "@/features/ai/use-providers";
import { useComputer } from "@/features/ai/where";
import { t, tn } from "@/i18n";
import { Button, ErrorNote, List, Section, Spinner } from "@/kit";
import { useMay } from "@/shell/role";
import { listedModel, offersAcpModels, offersZenFree } from "./opencode";
import { hasRoute } from "./route";

function firstOffer(list: Provider[]) {
  const installed = list.find(
    (p) =>
      p.kind === "program" &&
      !p.custom &&
      ["codex", "claude"].includes(p.id) &&
      (p.state === "off" || nextFor(p) === "sign_in"),
  );
  return (
    installed ??
    list.find(
      (p) =>
        p.kind === "api" &&
        !p.custom &&
        p.id === "openai" &&
        p.state !== "not_installed" &&
        nextFor(p) === "key",
    )
  );
}

// A saved choice stays above the alternatives, even when its program is
// missing or its sign-in has expired. Never guess between multiple accounts.
function resumeOffer(list: Provider[]) {
  const usual = list.filter((p) => p.default);
  const saved = usual.length ? usual : list.filter((p) => p.connected);
  return saved.length === 1 ? saved[0] : undefined;
}

function offerText(p: Provider) {
  if (p.kind === "api") {
    // A saved API connection may point to a different operator. Never show a
    // query string, credentials or private path in the welcome screen.
    if (p.base_url && URL.canParse(p.base_url)) {
      const url = new URL(p.base_url);
      if (["https:", "http:"].includes(url.protocol) && url.origin !== "https://api.openai.com")
        return t("Your key and the test go to {origin}. Check who runs this server and what they charge.", {
          origin: url.origin,
        });
    }
    return t("Use an OpenAI API key. You pay for usage separately from ChatGPT.");
  }
  return p.id === "codex"
    ? t("Use a ChatGPT plan that includes Codex. You’ll sign in if needed.")
    : t("Use a Claude plan that includes Claude Code. You’ll sign in if needed.");
}

/** First launch and Home offer the same real connections, including a way to finish a failed attempt. */
export function Choices({
  onReady,
  checkOnOpen = true,
  firstSetup = false,
  welcome,
}: {
  onReady?: () => void;
  checkOnOpen?: boolean;
  firstSetup?: boolean;
  welcome?: { resume: boolean; review: boolean; local: ReactNode; accounts: ReactNode };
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
  // Keep the same row mounted through a sign-in, including when a test changes
  // the order of the list. Never suggest a replacement for a saved connection.
  const [offer] = useState(() => {
    if (!welcome || welcome.review) return;
    const p = welcome.resume ? resumeOffer(list) : firstOffer(list);
    if (p) return { id: p.id, custom: p.custom, resume: welcome.resume };
  });
  const featured = list.find((p) => p.id === offer?.id && p.custom === offer.custom);
  const resuming = featured && (featured.default || featured.connected);
  const [showOptions, expand] = useState(welcome?.resume ?? false);
  const options = featured ? list.filter((p) => p !== featured) : list;
  const codex = firstSetup && options.find((p) => p.id === "codex" && !p.custom);
  const mayConnect = useMay("providers.connect");
  const ready = (p: Provider) => {
    if (works(p) && (!firstSetup || p.default)) onReady?.();
  };
  const managed = useCodexStatus(!!codex && mayConnect);
  const managedCodex = managed.available && managed.query.data && codex;
  // Keep the managed row in place while a release is checked, downloaded and selected.
  const other = managedCodex ? options.filter((p) => p.id !== managedCodex.id) : options;
  const here = other
    .filter((p) => p.kind !== "api" && p.state !== "not_installed")
    .sort((a, b) => Number(offersZenFree(b)) - Number(offersZenFree(a)));
  const installed =
    featured?.kind === "program" ||
    here.length > 0 ||
    (managedCodex && managedCodex.state !== "not_installed");
  // New rows begin as not_installed with no action. Offer real setup steps as
  // they arrive, even if another provider has yet to answer.
  const keys = options.filter((p) => p.kind === "api" && p.state !== "not_installed");
  const starters = keys.filter((p) => p.connected || p.custom || p.id === "openai" || p.id === "anthropic");
  const extraKeys = firstSetup && starters.length > 0 ? keys.filter((p) => !starters.includes(p)) : [];
  const absent = other.filter(
    (p) => p.kind !== "api" && p.state === "not_installed" && p.fix?.kind === "install",
  );
  const offered = installed ? [] : absent.slice(0, 2);
  const rest = absent.slice(offered.length);
  const plans = offered.every((p) => p.kind === "program");
  const alternatives =
    canCheck ||
    here.length > 0 ||
    !!managedCodex ||
    absent.length > 0 ||
    keys.length > 0 ||
    !!welcome?.local ||
    !!welcome?.accounts;
  // A download started earlier needs its progress and cancellation controls on return.
  const downloading = !!managedCodex && !!managed.query.data?.download;
  const interrupted = !!managedCodex && !!managed.query.data?.download_recovery;
  if (welcome && downloading && !showOptions) expand(true);
  const expanded = showOptions || downloading || interrupted || !!welcome?.review;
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
  const remaining = (
    <>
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
    </>
  );
  return (
    <div className="flex min-w-0 flex-col gap-4">
      {welcome && featured && (
        <div>
          <p className="text-sm text-fg2 wrap-anywhere">
            {resuming
              ? featured.default
                ? t("Usual AI across workspaces")
                : t("Saved connection")
              : offer?.resume
                ? costWords(featured, pc.here)
                : offerText(featured)}
          </p>
          <List>
            <ProviderRow
              key={featured.base_url ?? featured.id}
              p={featured}
              plain={featured.kind === "api"}
              main={(!expanded || !!resuming) && !busy}
              setupCodex={featured.id === "codex" && !featured.custom}
              onReady={ready}
            />
          </List>
        </div>
      )}
      {firstSetup && mayConnect && !error && !busy && !looking && !query.isFetching && (
        <FinishChoice list={list} />
      )}
      {welcome && alternatives && !downloading && !interrupted && !welcome.review && (
        <div>
          <Button
            kind={featured || expanded ? "ghost" : "primary"}
            size={featured || expanded ? "md" : "lg"}
            className="h-auto! min-h-10 w-full py-2 whitespace-normal!"
            icon={expanded ? ChevronUp : ChevronDown}
            aria-expanded={expanded}
            onClick={() => expand(!expanded)}
          >
            {expanded ? t("Show fewer options") : featured ? t("Other AI options") : t("Choose an AI")}
          </Button>
          {!expanded && (
            <p className="mt-1 text-center text-sm text-fg2">
              {t("Check for free options, local models and other accounts")}
            </p>
          )}
        </div>
      )}
      {welcome && !alternatives && !error && !featured && (
        <p role="status" className="text-sm text-fg2">
          {t("No AI connections are available yet. Check AI settings or look around first.")}
        </p>
      )}
      {welcome ? (
        <div className={expanded ? "contents" : "hidden"}>
          {welcome.local}
          {remaining}
          {welcome.accounts}
        </div>
      ) : (
        remaining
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
  if (check && !confirmed) return <p role="status">{t("Checking the saved model")}</p>;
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
                busy={choose.isPending && choose.variables?.id === p.id}
                onClick={() => choose.mutate({ id: p.id })}
              >
                {t("Use {name} by default", { name: p.account ? [p.name, p.account].join(" · ") : p.name })}
              </Button>
            ))}
          </div>
          {choose.error && <ErrorNote error={choose.error} />}
        </>
      )}
    </div>
  );
}
