import { ChevronDown, ChevronUp, RefreshCw } from "lucide-react";
import { type ReactNode, useRef, useState } from "react";
import { type Provider, useHas } from "@/engine";
import { useAsking, works } from "@/features/ai/ask";
import { useOpenCodeStatus } from "@/features/ai/opencode-copies";
import { useCodexStatus } from "@/features/ai/codex-copies";
import { costWords, nextFor } from "@/features/ai/next";
import { ProviderRow } from "@/features/ai/provider-row";
import { useProviders } from "@/features/ai/use-providers";
import { useComputer } from "@/features/ai/where";
import { t, tn } from "@/i18n";
import { Button, ErrorNote, List, Section, Spinner } from "@/kit";
import { useMay } from "@/shell/role";
import { isOpenCode, offersZenFree, ModelSetup } from "./opencode";
import { canGuideOpenCode, firstOffer, offerText } from "./offer";
import { CheckInstallation, PlanPicker, planName, usePlanPicker } from "./plan-picker";
import { SetupSteps } from "./setup-steps";
import { FinishChoice } from "./finish-choice";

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
    local: ((primary: boolean) => ReactNode) | null;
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
  const mayTest = useMay("providers.test");
  const maySave = useMay("providers.set_default");
  const catalogue = test && save && mayTest && maySave && mayConnect;
  const program = firstSetup && list.find(isOpenCode);
  const openStatus = useOpenCodeStatus(!!program && catalogue && !welcome?.remote);
  const setup = openStatus.available && openStatus.query.data && program;
  const openCode = catalogue
    ? list.find((p) => canGuideOpenCode(p) || (p === setup && !!p.before_connect?.trim()))
    : undefined;
  const picker = usePlanPicker(
    welcome?.review ? undefined : welcome?.optionsKey,
    list,
    !!welcome?.resume,
    openCode,
    managed.available ? managed.query.data : undefined,
    welcome?.remote === false,
  );
  const [offer] = useState(() => {
    if (!welcome || welcome.review) return;
    const support = { local: local && choices, catalogue };
    const first = firstOffer(list, support);
    // With no plan picker the recommended row appears immediately. Never
    // replace an existing account or an already selectable local model.
    const p = welcome.resume || first?.kind === "local" ? first : (openCode ?? first);
    const without = firstOffer(
      list.filter((item) => !planName(item) && item.id !== "hermes" && !isOpenCode(item)),
      support,
    );
    return {
      id: p?.id,
      custom: p?.custom,
      resume: welcome.resume,
      without: without?.id,
      saved: list.filter((item) => item.connected && item !== p).map((item) => item.id),
    };
  });
  const usual = list.find((p) => p.id === offer?.id && p.custom === offer.custom);
  const alternative = list.find((p) => !p.custom && p.id === offer?.without);
  const guided = picker.enabled;
  const featured = !guided
    ? usual
    : picker.checkingModels
      ? openCode
      : (picker.selected ?? (picker.without || alternative?.kind === "local" ? alternative : undefined));
  const guiding =
    featured &&
    (featured === openCode || !!planName(featured)) &&
    !(featured.connected && featured.state === "ready" && featured.answered_at) &&
    (featured.state !== "not_installed" ||
      featured.fix?.kind === "install" ||
      featured === setup ||
      (featured === codex && !!managed.query.data));
  const showingOpenCode = !!featured && featured === openCode;
  const resuming = featured && (featured.default || featured.connected);
  const featuredRow = useRef<HTMLUListElement>(null);
  const toggle = useRef<HTMLButtonElement>(null);
  // Resume the list in this window only. Never store a form, key or consent,
  // or start discovery again because the window was reloaded.
  const [showOptions, expand] = useState<boolean | undefined>(() => {
    try {
      if (welcome?.optionsKey && sessionStorage.getItem(welcome.optionsKey) === "open") return true;
    } catch {
      // Use the current download status until the owner makes a choice.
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
  // Keep saved accounts together, including a program that needs reinstalling.
  // Use the initial IDs so a newly connected row keeps its dialog and focus.
  const saved = list.filter(
    (p) =>
      p.connected &&
      (offer?.saved.includes(p.id) || (guided && offer?.resume && p === usual)) &&
      p !== featured,
  );
  const options = list.filter((p) => p !== featured && !saved.includes(p));
  const ready = (p: Provider) => {
    if (works(p) && (!firstSetup || p.default)) onReady?.();
  };
  // Keep installed programs in the same list while host ownership and copy
  // checks arrive. Moving a row to another section dismisses its open review.
  const codexHost = useHas("providers.codex_program") && mayConnect;
  const openHost = useHas("providers.opencode_program") && catalogue && !welcome?.remote;
  const codexSetup = managed.available && managed.query.data;
  const managedCodex =
    codex &&
    options.includes(codex) &&
    (codexSetup || (codexHost && codex.state !== "not_installed")) &&
    codex;
  const managedOpenCode =
    program &&
    options.includes(program) &&
    (setup || (openHost && program.state !== "not_installed")) &&
    program;
  const other = options.filter((p) => p !== managedCodex && p !== managedOpenCode);
  const here = other
    .filter((p) => p.kind !== "api" && p.state !== "not_installed")
    .sort((a, b) => Number(offersZenFree(b)) - Number(offersZenFree(a)));
  const found = managedCodex && managedCodex.state !== "not_installed" ? [managedCodex, ...here] : [...here];
  if (managedOpenCode && managedOpenCode.state !== "not_installed") found.push(managedOpenCode);
  const installed =
    saved.some((p) => p.kind !== "api" && p.state !== "not_installed") ||
    (featured && featured.kind !== "api" && featured.state !== "not_installed") ||
    found.length > 0;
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
  // A download started earlier needs its progress and cancellation controls on return.
  const openTransfer = !!setup && !!openStatus.query.data?.download;
  const openChecking = !!setup && openStatus.query.data?.release_check?.outcome === "checking";
  const downloading =
    (!!managedCodex && !!managed.query.data?.download) || (!!managedOpenCode && openTransfer);
  const interrupted =
    (!!managedCodex && !!managed.query.data?.download_recovery) ||
    (!!managedOpenCode && !!openStatus.query.data?.download_recovery);
  if (welcome && downloading && !showOptions) expand(true);
  const checking =
    (!!managedCodex && managed.query.data?.release_check?.outcome === "checking") ||
    (!!managedOpenCode && openChecking);
  const localFirst = featured?.kind === "local";
  const showLocal =
    !!welcome?.local &&
    !localFirst &&
    ((guided && picker.without) ||
      (!guided && !offer?.resume && (!featured || showingOpenCode || featured.kind === "api")));
  const pinned =
    checking ||
    downloading ||
    (!!welcome?.review && !showLocal) ||
    looking ||
    options.some((p) => asking[p.id]);
  const expanded = pinned || (showOptions ?? interrupted);
  const showPicker = guided && (!expanded || !!picker.selected || picker.without);
  const alternatives =
    canCheck ||
    here.length > 0 ||
    !!managedCodex ||
    !!managedOpenCode ||
    absent.length > 0 ||
    keys.length > 0 ||
    (!!welcome?.local && !showLocal) ||
    !!welcome?.accounts;
  const canCollapse = welcome && alternatives && !pinned;
  const pickerBusy =
    busy ||
    pinned ||
    !!welcome?.review ||
    openTransfer ||
    openChecking ||
    !!(
      picker.selected?.id === "codex" &&
      (managed.query.data?.download || managed.query.data?.release_check?.outcome === "checking")
    );
  const hasOffer = !!featured || guided || !!saved.length || showLocal;
  const getOpenCode = !!setup && featured === setup && setup.state === "not_installed";
  const getCodex =
    featured === codex && codex && codex.state === "not_installed" && managed.available && managed.query.data;
  const planPicker = showPicker && (
    <PlanPicker
      picker={picker}
      back={() => {
        showOptionsList(false);
        picker.choose();
      }}
      busy={pickerBusy}
      local={!!welcome?.local || (localFirst && !welcome?.remote)}
      openCode={openCode}
      hasKey={alternative?.kind === "api"}
      featured={!!featured}
    />
  );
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
          setupOpenCode={firstSetup && isOpenCode(p)}
          setupCodex={firstSetup && p.id === "codex" && !p.custom}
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
      {managedCodex && (
        <Section
          className="mb-0!"
          title={welcome?.remote || !codexSetup ? managedCodex.name : t("Codex on this Mac")}
        >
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
      {managedOpenCode && (
        <Section className="mb-0!" title={setup ? t("OpenCode on this Mac") : managedOpenCode.name}>
          <List>
            <ProviderRow p={managedOpenCode} setupOpenCode onReady={ready} />
          </List>
        </Section>
      )}
      {!here.length && refresh}
      {here.length > 0 && (
        <Section className="mb-0! [&>header]:flex-wrap [&>header]:gap-y-1" title={pc.on} aside={refresh}>
          {rows(here, { main: true })}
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
          {welcome && alternative?.id === "openai" && keys.includes(alternative) && (
            <p className="text-sm text-fg2 wrap-anywhere">{offerText(alternative)}</p>
          )}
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
      {(!localFirst || picker.without) && planPicker}
      {showLocal && !showingOpenCode && welcome.local?.(true)}
      {welcome && featured && (
        <div>
          {guiding && (
            <SetupSteps
              p={featured}
              remote={!!welcome.remote}
              managedOpenCode={getOpenCode ? openStatus.query.data : undefined}
              codex={managed.available ? managed.query.data : undefined}
            />
          )}
          {!guiding && (
            <p className="text-sm text-fg2 wrap-anywhere">
              {resuming
                ? featured.default
                  ? t("Usual AI across workspaces")
                  : t("Saved connection")
                : offer?.resume
                  ? costWords(featured, pc.here)
                  : offerText(featured)}
            </p>
          )}
          {guiding &&
            !welcome.remote &&
            !openTransfer &&
            !(featured.id === "codex" && managed.query.data?.download) && (
              <CheckInstallation key={featured.id} p={featured} />
            )}
          <ModelSetup value={showingOpenCode ? { key: welcome.optionsKey, row: featuredRow } : undefined}>
            <List
              ref={featuredRow}
              tabIndex={-1}
              aria-label={featured.name}
              className="narrow:[&>li>div:first-child]:flex-col narrow:[&>li>div:first-child]:items-stretch narrow:[&>li>div:first-child>div:last-child]:flex-wrap narrow:[&_button]:h-auto narrow:[&_button]:min-h-8 narrow:[&_button]:max-w-full narrow:[&_button]:whitespace-normal"
            >
              <ProviderRow
                key={JSON.stringify([featured.id, featured.base_url])}
                p={featured}
                plain={!resuming && !offer?.resume}
                main={
                  !getCodex &&
                  !getOpenCode &&
                  (!showLocal || showingOpenCode) &&
                  (!expanded || !!resuming) &&
                  !busy
                }
                setupOpenCode={showingOpenCode && !welcome.remote}
                setupCodex={featured.id === "codex" && !featured.custom}
                onReady={ready}
              />
            </List>
          </ModelSetup>
        </div>
      )}
      {showLocal && showingOpenCode && welcome.local?.(false)}
      {localFirst && !picker.without && planPicker}
      {firstSetup && mayConnect && !error && !busy && !looking && !welcome?.review && (
        <FinishChoice
          desktop={!!welcome && !welcome.remote}
          list={list}
          refreshing={query.isFetching}
          primary={!!welcome && !featured}
        />
      )}
      {saved.length > 0 && (
        <Section className="mb-0!" title={t("Saved connections")}>
          {rows(saved)}
        </Section>
      )}
      {canCollapse && (
        <div>
          <Button
            ref={toggle}
            kind={hasOffer || expanded ? "ghost" : "primary"}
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
            {expanded ? t("Show fewer options") : hasOffer ? t("Other AI options") : t("Choose an AI")}
          </Button>
          {!expanded && !guided && !showLocal && hint && (
            <p className="mt-1 text-center text-sm text-fg2 wrap-anywhere">{hint}</p>
          )}
        </div>
      )}
      {welcome && !alternatives && !hasOffer && !error && (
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
          {remaining}
          {!showLocal && welcome.local?.(!featured && !saved.length)}
          {welcome.accounts}
        </div>
      ) : (
        remaining
      )}
    </div>
  );
}
