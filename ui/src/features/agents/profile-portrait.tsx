import type { Agent, Generation } from "@/contracts";
import { useHas, useHasAll, useOp } from "@/engine";
import {
  ChatAssetPortrait,
  generatedPicture,
  portraitReviewOperations,
} from "@/features/content/chat-asset-portrait";
import { Thumb } from "@/features/content/common";
import { generationWords } from "@/features/content/words";
import { t } from "@/i18n";
import { said } from "@/i18n/said";
import { ErrorNote, StateLabel, Waiting } from "@/kit";
import { useMay } from "@/shell/role";
import { agentName } from "./names";
import { Face } from "./use-agents";
import { PictureButtons } from "./portrait";
import { PortraitGeneration, portraitGenerationOperations } from "./portrait-generation";

const operations = [...portraitGenerationOperations, ...portraitReviewOperations] as const;

export type ProfilePortraits = {
  ids: string[];
  onMade: (id: string) => void;
};

export function ProfilePortrait({ agent, ids, onMade }: { agent: Agent } & ProfilePortraits) {
  const supported = useHasAll(operations);
  const hasPicture = useHas("agents.set_portrait");
  const mayPicture = useMay("agents.set_portrait");
  const local = hasPicture && mayPicture;
  if (!supported && !local) return null;
  return (
    <div className="flex flex-col items-start gap-2 border-b border-line pb-2">
      <div className="flex flex-wrap items-center gap-2">
        <Face agent={agent} size={36} />
        <span className="text-sm font-medium wrap-anywhere">{agentName(agent)}</span>
        {supported && <PortraitGeneration agent={agent} onMade={onMade} />}
      </div>
      {local && <PictureButtons key={agent.id} a={agent} generation={false} />}
      {supported && !!ids.length && (
        <ul className="w-full max-h-36 space-y-2 overflow-y-auto">
          {ids.map((id) => (
            <li key={id}>
              <PortraitResult id={id} />
            </li>
          ))}
        </ul>
      )}
    </div>
  );
}

function PortraitResult({ id }: { id: string }) {
  const result = useOp("content.generation_get", { id }, { topics: ["content_generations"] });
  if (result.error) return <ErrorNote error={result.error} onRetry={() => void result.refetch()} />;
  const generation = result.data;
  if (!generation) return <Waiting rows={1} />;
  if (generation.id !== id || generation.kind !== "image")
    return <p role="alert">{t("The generation could not be found.")}</p>;
  if (generation.state === "done")
    return generation.asset_ids.length ? (
      <ul className="space-y-2">
        {generation.asset_ids.map((id) => (
          <li key={id}>
            <PortraitResultPicture id={id} generation={generation} />
          </li>
        ))}
      </ul>
    ) : (
      <p role="alert">{t("This Content picture is no longer available.")}</p>
    );
  return (
    <div className="space-y-1 text-sm wrap-anywhere" role="status">
      <StateLabel state={generation.state} words={generationWords} />
      {generation.error && <p>{said(generation.error)}</p>}
      {generation.notice && <p>{said(generation.notice)}</p>}
    </div>
  );
}

function PortraitResultPicture({ id, generation }: { id: string; generation: Generation }) {
  const result = useOp("content.asset_get", { id });
  if (result.error) return <ErrorNote error={result.error} onRetry={() => void result.refetch()} />;
  const asset = result.data?.asset;
  if (!asset) return <Waiting rows={1} />;
  if (asset.id !== id || !generatedPicture(asset, generation))
    return <p role="alert">{t("This Content picture is no longer available.")}</p>;
  return (
    <div className="flex flex-wrap items-center gap-2 text-sm">
      <Thumb asset={asset} small />
      <span className="min-w-0 flex-1 wrap-anywhere">{asset.name}</span>
      <ChatAssetPortrait asset={asset} />
    </div>
  );
}
