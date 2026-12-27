import { ChevronDown, ChevronUp } from "lucide-react";
import { useState } from "react";
import type { Provider } from "@/engine";
import { useAsking } from "@/features/ai/ask";
import { nextFor } from "@/features/ai/next";
import { ProviderRow } from "@/features/ai/provider-row";
import { useProviders } from "@/features/ai/use-providers";
import { useComputer } from "@/features/ai/where";
import { t } from "@/i18n";
import { Button, ErrorNote, List, Section, Spinner } from "@/kit";

/** First launch and Home offer the same real connections, including a way to finish a failed attempt. */
export function Choices({ onReady }: { onReady?: () => void }) {
  const { query, list, looking, look } = useProviders(true);
  const [more, setMore] = useState(false);
  const busy = Object.values(useAsking()).some(Boolean);
  const pc = useComputer();
  const here = list.filter((p) => p.kind !== "api" && p.state !== "not_installed");
  const keys = list.filter((p) => p.kind === "api");
  const absent = list.filter((p) => p.kind !== "api" && p.state === "not_installed");
  // Keep the engine's order. With nothing installed, lead with the two common plans.
  const none = !here.length && !looking && !query.error;
  const offered = none ? absent.slice(0, 2) : [];
  const rest = absent.slice(offered.length);
  const plans = offered.every((p) => p.kind === "program");
  const rows = (some: Provider[], { main = false, plain = false } = {}) => (
    <List>
      {some.map((p, i) => (
        <ProviderRow
          key={p.id}
          p={p}
          plain={plain}
          main={main && !busy && i === 0 && !p.note && nextFor(p) !== null}
          onReady={onReady}
        />
      ))}
    </List>
  );
  return (
    <div className="flex flex-col gap-5">
      {query.error ? (
        <ErrorNote error={query.error} onRetry={look} />
      ) : (
        <p className="flex items-center gap-2 text-fg2" role="status">
          {looking && !here.length ? (
            <>
              <Spinner /> {pc.looking}
            </>
          ) : none ? (
            pc.none
          ) : (
            t("Use one you already have, or add a key. You can change it at any time.")
          )}
        </p>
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
      {rest.length > 0 && !looking && (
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
