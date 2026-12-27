import { useEffect, useState } from "react";
import type { MeetingVisit } from "@/contracts";
import { useCall, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { meetRoom } from "./meeting-link";

export function reference(visit: MeetingVisit) {
  return [visit.platform, new Date(visit.requested_at).toLocaleString(), visit.id.slice(-6)].join(" · ");
}

export function VisitHistory({
  visits,
  invitation,
  show,
}: {
  visits: MeetingVisit[];
  invitation?: string;
  show: (visit: MeetingVisit) => void;
}) {
  const call = useCall();
  const workspace = useWorkspace().id;
  const [matches, setMatches] = useState<Set<string>>();
  const hasMeet = visits.some((visit) => visit.platform === "Google Meet");
  useEffect(() => {
    if (!invitation || !hasMeet) return;
    let stale = false;
    // Only after the owner opens the invitation. Keep no receipt payloads or links
    // in a query cache. Older visits remain accessible in the full meeting list.
    void Promise.all([meetRoom(workspace, invitation), call("receipts.list", {})])
      .then(([room, receipts]) => {
        if (stale) return;
        setMatches(
          new Set(
            receipts
              .filter(
                (r) =>
                  r.tool === "meetings.join" &&
                  r.workspace_id === workspace &&
                  (r.request as { room?: string } | null)?.room === room,
              )
              .map((r) => r.id),
          ),
        );
      })
      .catch(() => {
        if (!stale) setMatches(new Set());
      });
    return () => {
      stale = true;
    };
  }, [call, workspace, invitation, visits, hasMeet]);

  const recent = invitation ? visits.filter((v) => matches?.has(v.id)) : visits;
  if (!recent.length && !(invitation && hasMeet)) return null;
  return (
    <section className="border-t border-line pt-3">
      {!!recent.length && (
        <h3 className="mb-2 font-medium">
          {invitation ? t("Recent visits to this room") : t("Recent online meetings")}
        </h3>
      )}
      {recent.map((v) => (
        <button
          type="button"
          key={v.id}
          className="block w-full rounded-md p-2 text-left hover:bg-hover"
          onClick={() => show(v)}
        >
          {reference(v)} {!v.bot && t("Unconfirmed")}
        </button>
      ))}
      {invitation && (
        <p className="text-sm text-fg2">{t("For other visits, open Online meetings in Meeting notes.")}</p>
      )}
    </section>
  );
}
