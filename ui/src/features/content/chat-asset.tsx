import { useState } from "react";
import type { Asset } from "@/contracts";
import { useAction, useHas, useHasAll, useOp } from "@/engine";
import { t } from "@/i18n";
import { Button, ErrorNote, bytes, useStore } from "@/kit";
import { previews } from "@/kit/privacy";
import { useCan, useOwner } from "@/shell/role";
import { go } from "@/shell/router";
import { AssetActions, Download, Player } from "./assets";
import { ChatAssetPortrait } from "./chat-asset-portrait";
import { Thumb, TOPICS } from "./common";
import { CopyGeneration } from "./generate";

/** The chat points to an immutable library asset. Its original Files path may now contain entirely different bytes. */
export default function ChatAsset({ asset }: { asset: Asset }) {
  const { project_id, generation_id, model, render_id } = asset.provenance;
  const can = useCan();
  const pictures = useStore(previews, (p) => p.pictures);
  const link = useHas("content.asset_link") && can("content.asset_link");
  const thumb = useHas("content.thumbnail") && can("content.thumbnail");
  const restore = useHas("content.asset_restore");
  const owner = useOwner();
  const generate =
    useHasAll([
      "content.generation_draft",
      "content.providers",
      "content.generate_quote",
      "content.generate",
    ]) &&
    owner &&
    !!generation_id;
  const [requested, show] = useState(false);
  const preview = requested || ((pictures || asset.kind === "audio") && asset.size <= 3 * 1024 * 1024);
  const [attempt, retry] = useState(0);
  const [seen, ready] = useState(false);
  if (asset.state !== "active")
    return (
      <div className="flex items-center gap-2 text-sm">
        {t("Archived")} {restore && <AssetActions asset={asset} />}
      </div>
    );
  const playable = link && ["image", "audio", "video"].includes(asset.kind);
  return (
    <div className="flex flex-col gap-2">
      {playable && preview ? (
        <Player
          key={attempt}
          asset={asset}
          onReady={() => ready(true)}
          onRetry={() => {
            ready(false);
            retry(attempt + 1);
          }}
        />
      ) : (
        <div className="flex items-center gap-2">
          {pictures && thumb && <Thumb small asset={asset} />}
          {playable && (
            <Button size="sm" onClick={() => show(true)}>
              {t("Preview")}
            </Button>
          )}
        </div>
      )}
      <p className="text-xs text-fg2 wrap-anywhere">
        {[
          asset.width && asset.height ? asset.width + " × " + asset.height : asset.mime,
          bytes(asset.size),
          model,
        ]
          .filter(Boolean)
          .join(" · ")}
      </p>
      <div className="flex flex-wrap gap-2">
        <AssetActions asset={asset} />
        {link && <Download id={asset.id} name={asset.name} />}
        {generation_id && generate && <CopyGeneration id={generation_id} assetId={asset.id} />}
        {generation_id && <ChatAssetPortrait asset={asset} />}
        {project_id && can("content.project_get") && (
          <Button size="sm" onClick={() => go("/content/projects/" + project_id)}>
            {t("Open project")}
          </Button>
        )}
      </div>
      {generate && (
        <p className="text-xs text-fg2">
          {t("Opening this copy is free. You’ll review the cost before making another.")}
        </p>
      )}
      {project_id &&
        render_id &&
        playable &&
        preview &&
        can("content.project_get") &&
        can("content.render_get") && (
          <Proof projectId={project_id} renderId={render_id} assetId={asset.id} seen={seen} />
        )}
    </div>
  );
}

function Proof({
  projectId,
  renderId,
  assetId,
  seen,
}: {
  projectId: string;
  renderId: string;
  assetId: string;
  seen: boolean;
}) {
  const owner = useOwner();
  // Older engines ignore expected_asset_id. Only offer approval on engines with the new binding.
  const supported = useHas("content.generation_draft");
  const project = useOp("content.project_get", { id: projectId }, { topics: TOPICS });
  const render = useOp("content.render_get", { id: renderId }, { topics: TOPICS });
  const review = useAction("content.review", { quiet: true });
  const p = project.data;
  const r = render.data;
  const issue = project.error ?? render.error;
  if (issue) return <ErrorNote error={issue} />;
  if (!p || !r) return null;
  if (
    r.project_id !== p.id ||
    r.asset_id !== assetId ||
    r.project_version !== p.version ||
    r.state !== "done"
  )
    return (
      <p className="text-sm text-fg2">
        {t("This file does not match the current project. Open the project to review it.")}
      </p>
    );
  return (
    <div className="flex flex-wrap items-center gap-2 border-t border-line pt-2">
      <p className="min-w-0 flex-1 text-sm wrap-anywhere">
        {p.title} · {t("Version {n}", { n: p.version })}
      </p>
      {p.state === "approved" ? (
        <span className="text-sm">{t("Approved")}</span>
      ) : (
        owner &&
        supported &&
        p.state !== "archived" &&
        seen && (
          <Button
            size="sm"
            busy={review.isPending}
            onClick={() =>
              review.mutate({
                id: p.id,
                action: "approve",
                expected_version: p.version,
                expected_state: p.state,
                expected_asset_id: assetId,
              })
            }
          >
            {t("Approve")}
          </Button>
        )
      )}
      {review.error && <ErrorNote error={review.error} />}
    </div>
  );
}
