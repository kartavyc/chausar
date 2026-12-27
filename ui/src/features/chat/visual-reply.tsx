import { createContext, use, useMemo, lazy, Suspense } from "react";
import { type Message, useHas } from "@/engine";
import { useMay } from "@/shell/role";
import { Waiting } from "@/kit";
import { offer, posters, selectedPoster, type PosterLink } from "./business-data";
import { t } from "@/i18n";
import { Code } from "@/kit/code";
import { ChatApp } from "./apps";
import { PageReader } from "./file-preview";
import { FlowPreview } from "./flow-preview";
import { nativeChart, readChart, isNativeChart } from "./chart-data";
import { SpecialPlot } from "./special-plot";
import { requestedSettings } from "../settings/targets";
import { teammate } from "./teammate";
import { SettingsCard } from "./settings-card";
import { parseReplyForm, parseReplyTable } from "./reply-blocks";
import { ProductComparison } from "./product-comparison";

import type { Source } from "../dashboards/pin";

const Teammate = lazy(() => import("./teammate-card"));
const Offer = lazy(() => import("./offer"));
const PosterBoard = lazy(() => import("./poster-board"));
const ReplyForm = lazy(() => import("./reply-form"));
const ReplyTable = lazy(() => import("./reply-table"));
export const PosterOrigin = createContext<
  { message: Message; review?: (link: PosterLink) => void } | undefined
>(undefined);
export const ChartOrigin = createContext<Source | undefined>(undefined);

/** Only app-owned controls handle data from replies. A poster opens a separate review before saving.
 * No instructions, event handlers, URLs or browser permissions come from a code block. */
export function VisualReply({ language, source, line }: { language: string; source: string; line?: number }) {
  const origin = use(ChartOrigin);
  const chart = useMemo(() => readChart(language, source), [language, source]);
  const owner = use(PosterOrigin);
  const trustedBlock = Boolean(line && origin && owner && origin.message_id === owner.message.id);
  const formBlock = useMemo(
    () => (language === "form" && trustedBlock ? parseReplyForm(source) : undefined),
    [language, trustedBlock, source],
  );
  const tableBlock = useMemo(
    () => (language === "table" && trustedBlock ? parseReplyTable(source) : undefined),
    [language, trustedBlock, source],
  );
  if (language === "products" && line && owner && origin?.message_id === owner.message.id) {
    return (
      <ProductComparison
        block={{
          conversation_id: owner.message.conversation_id,
          message_id: owner.message.id,
          updated_at: owner.message.updated_at,
          part: origin.part,
          line,
        }}
        text={source}
      />
    );
  }
  if (language === "teammate" && line && owner && origin?.message_id === owner.message.id) {
    const draft = teammate(owner.message, origin.part, line, source);
    if (draft)
      return (
        <Suspense fallback={<Waiting />}>
          <Teammate key={owner.message.id} proposal={draft} message={owner.message} />
        </Suspense>
      );
  }
  const settings = language === "settings" && line && owner ? requestedSettings(source) : undefined;
  if (settings) return <SettingsCard ids={settings} />;
  const ideas =
    language === "poster" && line && origin && owner && origin.message_id === owner.message.id
      ? posters(source)
      : undefined;
  const link = ideas && line && origin ? { part: origin.part, line, source } : undefined;
  const example = language === "offer" && line && owner ? offer(source) : undefined;
  const blockKey = origin && line ? `${origin.message_id}:${origin.part}:${line}` : undefined;
  const board =
    ideas && link && owner && selectedPoster(owner.message, { ...link, index: 0 }) ? (
      <Designs link={link} ideas={ideas} review={owner.review} />
    ) : undefined;
  const diagram = language === "mermaid" || language === "mmd";
  const page = language === "html" && source.length <= 48000;
  if (!chart && !diagram && !page && !example && !board && !formBlock && !tableBlock)
    return (
      <>
        {(language === "offer" ||
          language === "poster" ||
          language === "teammate" ||
          language === "form" ||
          language === "table") && (
          <p className="text-sm text-mute">
            {t("This preview is incomplete. Ask the agent to check the values.")}
          </p>
        )}
        {language === "chart" && (
          <p className="text-sm text-mute">
            {t("Check the chart type, column names and values. Here is the original data.")}
          </p>
        )}
        <Code value={source} className="my-3" />
      </>
    );
  const pin = chart && origin && line ? { ...origin, fence: { line, chart } } : undefined;
  const title = chart?.title || chart?.header.slice(1).join(", ");
  return (
    <div className="my-3 min-w-0 text-base">
      {formBlock ? (
        <ChatApp title={formBlock.title}>
          <Suspense fallback={<Waiting />}>
            <ReplyForm key={blockKey} spec={formBlock} source={source} />
          </Suspense>
        </ChatApp>
      ) : tableBlock ? (
        <ChatApp title={tableBlock.title}>
          <Suspense fallback={<Waiting />}>
            <ReplyTable key={blockKey} spec={tableBlock} source={source} />
          </Suspense>
        </ChatApp>
      ) : example ? (
        <ChatApp title={example.title}>
          <Suspense fallback={<Waiting />}>
            <Offer key={source} {...example} />
          </Suspense>
        </ChatApp>
      ) : board ? (
        board
      ) : chart ? (
        isNativeChart(chart) ? (
          <ChatApp source={pin} spec={nativeChart(chart)} title={title} unit={chart.unit} />
        ) : (
          <ChatApp source={pin} title={title} unit={chart.unit}>
            <SpecialPlot chart={chart} />
          </ChatApp>
        )
      ) : diagram ? (
        <ChatApp title={t("Flow diagram")}>
          <FlowPreview source={source} />
        </ChatApp>
      ) : (
        <ChatApp title={t("Page preview")}>
          <PageReader html={source} />
        </ChatApp>
      )}
      <details className="text-sm">
        <summary className="w-fit cursor-pointer text-mute hover:text-fg">{t("Source")}</summary>
        <Code className="mt-2" value={source} />
      </details>
    </div>
  );
}

function Designs({
  link,
  ideas,
  review,
}: {
  link: Omit<PosterLink, "index">;
  ideas: NonNullable<ReturnType<typeof posters>>;
  review?: (link: PosterLink) => void;
}) {
  const available = useHas("content.design_preview");
  const allowed = useMay("content.design_preview");
  if (!allowed || !available)
    return (
      <ul className="space-y-2">
        {ideas.map((p, i) => (
          <li key={i}>
            <strong>{p.headline}</strong>
            <p>{p.subline}</p>
          </li>
        ))}
      </ul>
    );
  return (
    <ChatApp title={t("Post designs")}>
      <Suspense fallback={<Waiting />}>
        <PosterBoard key={link.source} options={ideas} link={link} review={review} />
      </Suspense>
    </ChatApp>
  );
}
