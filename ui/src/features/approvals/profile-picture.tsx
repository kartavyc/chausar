import { useLayoutEffect, useMemo, useState } from "react";
import type { Approval } from "@/contracts";
import { useQuery } from "@tanstack/react-query";
import { opQuery, useEngine, useWorkspace } from "@/engine";
import { pictureUrl } from "@/features/agents/portrait-pixels";
import { t } from "@/i18n";
import { Button, Waiting } from "@/kit";

export function hasProfilePicture(a: Approval) {
  return a.facts.shown?.some((line) => !line.written && line.label === "Profile picture");
}

// Only mounted for the answering owner. The approval contains a digest,
// never a data URL. Hide stale pixels during a permissions or file refresh.
export function ProfilePictureReview({
  approval,
  ready,
}: {
  approval: Approval;
  ready: (bound?: string) => void;
}) {
  const request = {
    id: approval.facts.object_id ?? "",
    proposal_id: approval.id,
    revision: approval.facts.bound ?? "",
  };
  const engine = useEngine();
  const workspace = useWorkspace().id;
  const query = useQuery({
    ...opQuery(engine, workspace, "agents.portrait", request, [
      "files",
      "messages",
      "policies",
      "approvals",
      "devices",
      "providers",
      "workspaces",
    ]),
    enabled: workspace === approval.workspace_id && !!request.id && !!request.revision,
    gcTime: 0,
    retry: false,
    refetchOnMount: "always",
  });
  const [loaded, setLoaded] = useState(false);
  const [failed, fail] = useState(false);
  const src = useMemo(() => {
    try {
      return query.data && pictureUrl(query.data);
    } catch {
      return null;
    }
  }, [query.data]);
  const loading = query.isFetching;
  const unavailable = !!query.error || !src || failed;
  useLayoutEffect(() => {
    if (loaded && !unavailable && !loading) ready(request.revision);
    return () => ready(undefined);
  }, [loaded, unavailable, loading, ready, request.revision]);
  if (loading) return <Waiting rows={1} />;
  if (unavailable)
    return (
      <div role="alert" className="mb-3 space-y-2 text-sm">
        <p>{t("This picture could not be checked. Try again or attach it in a new request.")}</p>
        <Button
          size="sm"
          onClick={() => {
            fail(false);
            void query.refetch();
          }}
        >
          {t("Try again")}
        </Button>
      </div>
    );
  return (
    <figure className="mb-3 flex items-center gap-3">
      <img
        width={96}
        height={96}
        className="size-20 shrink-0 rounded-[28%] bg-wash"
        src={src}
        alt={t("Proposed profile picture")}
        onLoad={() => setLoaded(true)}
        onError={() => fail(true)}
      />
      <figcaption className="text-sm text-fg2">{t("This is how the picture will look in chat.")}</figcaption>
    </figure>
  );
}
