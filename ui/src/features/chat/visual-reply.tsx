import { createContext, use, useMemo, lazy, Suspense } from "react";
import { type Message, useHas } from "@/engine";
import { useMay } from "@/shell/role";
import { Waiting } from "@/kit";
import { offer, posters, selectedPoster, type PosterLink } from "./business-data";
import { t } from "@/i18n";
import { replyMath } from "@/kit/reply-math";
import { Code } from "@/kit/code";
import { ChatApp } from "./apps";
import { inertPage, PageReader } from "./file-preview";
import { FlowPreview } from "./flow-preview";
import { isChartLanguage, nativeChart, readChart, isNativeChart } from "./chart-data";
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
  { message: Message; review?: (link: PosterLink) => void; replyTo?: string } | undefined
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
  const math =
    line && (language === "math" || language === "latex" || language === "tex")
      ? replyMath(source)
      : undefined;
  const diagram = language === "mermaid" || language === "mmd";
  const page = language === "html" && source.length <= 48000;
  if (!math && !chart && !diagram && !page && !example && !board && !formBlock && !tableBlock)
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
        {isChartLanguage(language) && (
          <p className="text-sm text-mute">
            {t("Check the chart type, column names and values. Here is the original data.")}
          </p>
        )}
        <Code value={source} language={language} className="my-3" />
      </>
    );
  const pin = chart && origin && line ? { ...origin, fence: { line, chart } } : undefined;
  const title = (chart && titleText(chart.title)) || chart?.header.slice(1).join(", ");
  return (
    <div className="my-3 min-w-0 text-base">
      {math ? (
        math
      ) : formBlock ? (
        <ChatApp title={formBlock.title}>
          <Suspense fallback={<Waiting />}>
            <ReplyForm key={blockKey} spec={formBlock} source={source} messageId={owner?.replyTo} />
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
        <HtmlReply source={source} titled={line !== undefined} />
      )}
      <details className="text-sm">
        <summary className="w-fit cursor-pointer text-mute hover:text-fg">{t("Source")}</summary>
        <Code className="mt-2" value={source} />
      </details>
    </div>
  );
}

const headElements = new Set(["base", "link", "meta", "script", "style"]);

function titleText(text: string) {
  const words = text.replace(/\s+/gu, " ").trim();
  if (/[\p{Cc}\p{Cs}\u061c\u200b\u200e\u200f\u202a-\u202e\u2066-\u2069]/u.test(words)) return;
  const characters = Array.from(words);
  return characters.length <= 140 ? words : characters.slice(0, 139).join("") + "…";
}

function pageTitle(page: DocumentFragment) {
  // The template parser flattens document wrappers. Only look at leading HTML metadata.
  for (const node of page.childNodes) {
    if (
      node.nodeType === Node.COMMENT_NODE ||
      (node.nodeType === Node.TEXT_NODE && !node.textContent?.trim())
    )
      continue;
    if (!(node instanceof Element) || node.namespaceURI !== "http://www.w3.org/1999/xhtml") break;
    if (node.localName === "title") return titleText(node.textContent ?? "");
    if (!headElements.has(node.localName)) break;
  }
}

function HtmlReply({ source, titled }: { source: string; titled: boolean }) {
  const page = useMemo(() => inertPage(source), [source]);
  const title = titled ? pageTitle(page) : undefined;
  return (
    <ChatApp title={title || t("Page preview")}>
      <PageReader page={page} />
    </ChatApp>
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
    <ChatApp title={(ideas.length === 1 && titleText(ideas[0]!.headline)) || t("Post designs")}>
      <Suspense fallback={<Waiting />}>
        <PosterBoard key={link.source} options={ideas} link={link} review={review} />
      </Suspense>
    </ChatApp>
  );
}
