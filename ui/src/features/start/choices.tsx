import { ChevronDown, ChevronUp, RefreshCw } from "lucide-react";
import { type ReactNode, useRef, useState } from "react";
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
import { firstOffer, offerText } from "./offer";
import { PlanPicker, planName, usePlanPicker } from "./plan-picker";
import { hasRoute } from "./route";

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
  welcome?: {
    remote?: boolean;
    optionsKey?: string;
    resume: boolean;
    review: boolean;
    local: ReactNode;
    accounts: ReactNode;
  };
}) {
  const { error, list, looking, look, query } = useProviders(checkOnOpen);
  const hasDetect = useHas("providers.detect");
  const mayDetect = useMay("providers.detect");
  const canCheck = hasDetect && mayDetect;
  const [more, setMore] = useState(false);
  const [allKeys, showKeys] = useState(false);
  const [checked, setChecked] = useState(false);
  const asking = useAsking();
  const busy = Object.values(asking).some(Boolean);
  const local = useHas("providers.choose_local");
  const choices = useHas("providers.choices");
  const test = useHas("providers.test");
  const save = useHas("providers.set_default");
  const computer = useComputer();
  // A saved server can also have a loopback address. Only the desktop's
  // injected host may be described as this computer during setup.
  const pc = welcome?.remote
    ? {
        here: false,
        on: t("On the computer Chausar runs on"),
        looking: t("Looking on the computer Chausar runs on"),
        none: t("None was found on the computer Chausar runs on. Install one there, or add a key."),
      }
    : computer;
  // Keep the same row mounted through a sign-in, including when a test changes
  // the order of the list. Never suggest a replacement for a saved connection.
  const mayConnect = useMay("providers.connect");
  const codex = firstSetup && list.find((p) => p.id === "codex" && !p.custom);
  const managed = useCodexStatus(!!codex && mayConnect);
  const picker = usePlanPicker(
    welcome?.optionsKey,
    list,
    !!(welcome?.resume || welcome?.review),
    !!managed.query.data,
  );
  const [offer] = useState(() => {
    if (!welcome || welcome.review) return;
    const support = { local: local && choices, catalogue: test && save };
    const p = firstOffer(list, support);
    const without = firstOffer(
      list.filter((item) => !planName(item) && item.id !== "hermes"),
      support,
    );
    return { id: p?.id, custom: p?.custom, resume: welcome.resume, without: without?.id };
  });
  const usual = list.find((p) => p.id === offer?.id && p.custom === offer.custom);
  const alternative = list.find((p) => !p.custom && p.id === offer?.without);
  const guided = picker.enabled;
  const featured = !guided
    ? usual
    : (picker.selected ?? (picker.without || alternative?.kind === "local" ? alternative : undefined));
  const resuming = featured && (featured.default || featured.connected);
  const toggle = useRef<HTMLButtonElement>(null);
  // Resume the list in this window only. Never store a form, key or consent,
  // or start discovery again because the window was reloaded.
  const [showOptions, expand] = useState(() => {
    if (welcome?.resume) return true;
    if (!welcome?.optionsKey) return false;
    try {
      return sessionStorage.getItem(welcome.optionsKey) === "open";
    } catch {
      return false;
    }
  });
  const showOptionsList = (open: boolean) => {
    expand(open);
    if (!welcome?.optionsKey) return;
    try {
      if (open) sessionStorage.setItem(welcome.optionsKey, "open");
      else sessionStorage.removeItem(welcome.optionsKey);
    } catch {
      // Storage may be unavailable. Keep the current visit usable.
    }
  };
  const options = featured ? list.filter((p) => p !== featured) : list;
  const ready = (p: Provider) => {
    if (works(p) && (!firstSetup || p.default)) onReady?.();
  };
  const managedCodex = managed.available && managed.query.data && codex !== featured && codex;
  // Keep the managed row in place while a release is checked, downloaded and selected.
  const other = managedCodex ? options.filter((p) => p.id !== managedCodex.id) : options;
  const here = other
    .filter((p) => p.kind !== "api" && p.state !== "not_installed")
    .sort((a, b) => Number(offersZenFree(b)) - Number(offersZenFree(a)));
  const found = managedCodex && managedCodex.state !== "not_installed" ? [managedCodex, ...here] : here;
  const installed =
    (featured && featured.kind !== "api" && featured.state !== "not_installed") || found.length > 0;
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
  const checking = !!managedCodex && managed.query.data?.release_check?.outcome === "checking";
  const pinned =
    checking ||
    downloading ||
    interrupted ||
    !!welcome?.review ||
    looking ||
    options.some((p) => asking[p.id]);
  const expanded = showOptions || pinned;
  const canCollapse = welcome && alternatives && !pinned;
  const showPicker = guided && (!expanded || !!picker.selected || picker.without);
  const localFirst = featured?.kind === "local";
  const showLocal = showPicker && picker.without && !!welcome?.local && !localFirst;
  const pickerBusy =
    busy || !!welcome?.review || !!(picker.selected?.id === "codex" && managed.query.data?.download);
  const hint = found.length
    ? t("Also found · {names}", {
        names: found
          .slice(0, 3)
          .map((p) => p.name)
          .join(", "),
      })
    : managedCodex
      ? t("You can set up Codex if your ChatGPT plan includes it.")
      : welcome?.local
        ? t("Check Ollama and LM Studio without signing in.")
        : null;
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
        <Section className="mb-0!" title={welcome?.remote ? managedCodex.name : t("Codex on this Mac")}>
          {welcome && !managedCodex.connected && (
            <p className="text-sm text-fg2">
              {t("Use a ChatGPT plan that includes Codex. You’ll sign in if needed.")}
            </p>
          )}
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
    <div
      role="group"
      aria-label={t("Choose an AI")}
      className="flex min-w-0 flex-col gap-4"
      onKeyDown={(event) => {
        if (
          event.key === "Escape" &&
          !expanded &&
          showPicker &&
          !pickerBusy &&
          (picker.without || picker.selected) &&
          !event.defaultPrevented &&
          event.currentTarget.contains(event.target as Node) &&
          !(event.target as HTMLElement).closest("input,select,textarea")
        ) {
          event.preventDefault();
          picker.choose();
        }
      }}
    >
      {showPicker && (!localFirst || picker.without) && <PlanPicker picker={picker} busy={pickerBusy} />}
      {showLocal && welcome.local}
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
              key={JSON.stringify([featured.id, featured.base_url])}
              p={featured}
              plain={!resuming && !offer?.resume}
              main={!showLocal && (!expanded || !!resuming) && !busy}
              setupCodex={featured.id === "codex" && !featured.custom}
              onReady={ready}
            />
          </List>
        </div>
      )}
      {showPicker && localFirst && !picker.without && <PlanPicker picker={picker} busy={pickerBusy} />}
      {firstSetup && mayConnect && !error && !busy && !looking && !query.isFetching && (
        <FinishChoice list={list} />
      )}
      {canCollapse && (
        <div>
          <Button
            ref={toggle}
            kind={featured || guided || expanded ? "ghost" : "primary"}
            size={featured || expanded ? "md" : "lg"}
            className="h-auto! min-h-10 w-full py-2 whitespace-normal!"
            icon={expanded ? ChevronUp : ChevronDown}
            aria-expanded={expanded}
            onClick={() => showOptionsList(!expanded)}
            onKeyDown={(event) => {
              if (expanded && event.key === "Escape") {
                event.preventDefault();
                showOptionsList(false);
              }
            }}
          >
            {expanded
              ? t("Show fewer options")
              : featured || guided
                ? t("Other AI options")
                : t("Choose an AI")}
          </Button>
          {!expanded && !guided && hint && (
            <p className="mt-1 text-center text-sm text-fg2 wrap-anywhere">{hint}</p>
          )}
        </div>
      )}
      {welcome && !alternatives && !error && !featured && !guided && (
        <p role="status" className="text-sm text-fg2">
          {t("No AI connections are available yet. Check AI settings or look around first.")}
        </p>
      )}
      {welcome ? (
        <div
          role="group"
          aria-label={t("Other AI options")}
          className={expanded ? "contents" : "hidden"}
          onKeyDown={(event) => {
            if (
              canCollapse &&
              event.key === "Escape" &&
              !event.defaultPrevented &&
              event.currentTarget.contains(event.target as Node)
            ) {
              event.preventDefault();
              showOptionsList(false);
              toggle.current?.focus();
            }
          }}
        >
          {welcome.accounts}
          {!showLocal && welcome.local}
          {remaining}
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
