import { ChevronDown, ChevronUp } from "lucide-react";
import { useState } from "react";
import { type Provider, useHas } from "@/engine";
import { useAsking } from "@/features/ai/ask";
import { nextFor } from "@/features/ai/next";
import { ProviderRow } from "@/features/ai/provider-row";
import { useProviders } from "@/features/ai/use-providers";
import { useComputer } from "@/features/ai/where";
import { t } from "@/i18n";
import { Button, ErrorNote, List, Section, Spinner } from "@/kit";
import { useMay } from "@/shell/role";
import { offersZenFree } from "./opencode";

/** First launch and Home offer the same real connections, including a way to finish a failed attempt. */
export function Choices({ onReady, checkOnOpen = true }: { onReady?: () => void; checkOnOpen?: boolean }) {
  const { error, list, looking, look, query } = useProviders(checkOnOpen);
  const hasDetect = useHas("providers.detect");
  const mayDetect = useMay("providers.detect");
  const canCheck = hasDetect && mayDetect;
  const [more, setMore] = useState(false);
  const [checked, setChecked] = useState(false);
  const busy = Object.values(useAsking()).some(Boolean);
  const pc = useComputer();
  const here = list
    .filter((p) => p.kind !== "api" && p.state !== "not_installed")
    .sort((a, b) => Number(offersZenFree(b)) - Number(offersZenFree(a)));
  // New rows begin as not_installed with no action. Offer real setup steps as
  // they arrive, even if another provider has yet to answer.
  const keys = list.filter((p) => p.kind === "api" && p.state !== "not_installed");
  const absent = list.filter(
    (p) => p.kind !== "api" && p.state === "not_installed" && p.fix?.kind === "install",
  );
  const offered = here.length ? [] : absent.slice(0, 2);
  const rest = absent.slice(offered.length);
  const plans = offered.every((p) => p.kind === "program");
  const rows = (some: Provider[], { main = false, plain = false } = {}) => (
    <List>
      {some.map((p, i) => (
        <ProviderRow
          key={p.id}
          p={p}
          plain={plain}
          main={main && !busy && i === 0 && !p.before_connect && !p.note && nextFor(p) !== null}
          onReady={onReady}
        />
      ))}
    </List>
  );
  return (
    <div className="flex flex-col gap-5">
      {error ? (
        <ErrorNote
          error={error}
          onRetry={query?.error ? () => void query.refetch() : canCheck ? look : undefined}
        />
      ) : (
        (checkOnOpen || checked || here.length > 0) && (
          <p className="flex items-center gap-2 text-fg2" role="status">
            {looking ? (
              <>
                <Spinner /> {pc.looking}
              </>
            ) : !here.length ? (
              pc.none
            ) : here.some(offersZenFree) ? (
              t("Choose an OpenCode Zen model without an API key, or use another AI.")
            ) : (
              t("Use one you already have, or add a key. You can change it at any time.")
            )}
          </p>
        )
      )}
      {!checkOnOpen && canCheck && (
        <div>
          <Button
            onClick={() => {
              setChecked(true);
              look();
            }}
            busy={looking}
          >
            {t("Check other AI options")}
          </Button>
        </div>
      )}
      {here.length > 0 && (
        <Section className="mb-0!" title={pc.on}>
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
          {rows(keys, { plain: true })}
        </Section>
      )}
      {rest.length > 0 && (
        <div>
          <Button
            kind="ghost"
            icon={more ? ChevronUp : ChevronDown}
            className="-ml-3"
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
