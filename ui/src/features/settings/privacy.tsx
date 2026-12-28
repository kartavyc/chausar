import { Diagnostics, UsageChoice } from "@/features/privacy/controls";
import { SettingTarget } from "./target";
import { ArrowRight, Files, Mic, NotebookPen, RotateCcw } from "lucide-react";
import { useEffect, useState } from "react";
import { useCurrentServer, useEngine, useHasAll, useOp, useStatus, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { Button, ErrorNote, List, Row, Section, Switch, Waiting, useStore } from "@/kit";
import { previews, previewDefaults, savedPreviews } from "@/kit/privacy";
import { draftCount, useDraftKeys } from "@/features/chat/drafts";
import { meetingCount } from "@/features/chat/meeting-store";
import { useMeetingScope } from "@/features/chat/meeting-host";
import { notebookKey, readBook } from "@/features/work/notebook";
import { useCan } from "@/shell/role";
import { LegacyErasure } from "./legacy-erasure";
import { RecordingLibrary } from "./recording-library";
import { TrustedChatSites } from "./trusted-chat-sites";

export function Privacy() {
  const display = useStore(previews);
  const saved = savedPreviews();
  const ws = useWorkspace();
  const server = useCurrentServer();
  const engine = useEngine();
  const status = useStatus();
  const meeting = useMeetingScope();
  const me = useOp("people.me", {}, { topics: ["devices", "workspaces"] });
  const id = me.data?.device_id ?? (me.data?.role === "owner" ? "owner" : null);
  const notes = notebookKey(server.url, ws.id, me.data);
  const [refresh, update] = useState(0);
  const recordings =
    meeting && (status.state === "online" || (meeting.host && status.state === "connecting"));
  const canManageRecordings = () => {
    const current = engine.getStatus();
    return !!recordings && (meeting.host ? current.state !== "denied" : current === status);
  };
  return (
    <>
      <TrustedChatSites />
      <Section
        title={t("Chat previews")}
        aside={
          <Button
            size="sm"
            icon={RotateCcw}
            disabled={display.excerpts && display.pictures && saved}
            onClick={() => previews.set(previewDefaults)}
          >
            {t("Reset previews")}
          </Button>
        }
      >
        <p className="mb-4 text-sm text-fg2">
          {t(
            "These display choices apply across workspaces in this app or browser profile. Reset turns both previews on.",
          )}
        </p>
        <div className="space-y-4 rounded-xl border border-line bg-surface p-4">
          <SettingTarget name="chat-previews">
            <Switch
              label={t("Show chat excerpts")}
              checked={display.excerpts}
              onChange={(excerpts) => previews.set((p) => ({ ...p, excerpts }))}
              hint={t(
                "Show message text in the chat list and recent work on Home. Titles, searches and open chats can still reveal details.",
              )}
            />
          </SettingTarget>
          <SettingTarget name="photo-previews">
            <Switch
              label={t("Show attached pictures automatically")}
              checked={display.pictures}
              onChange={(pictures) => previews.set((p) => ({ ...p, pictures }))}
              hint={t("When off, picture attachments in chat messages show a file name. Open one to see it.")}
            />
          </SettingTarget>
        </div>
        {!saved && (
          <p role="alert" className="mt-2 text-sm text-fail">
            {t(
              "Only this window changed. Check your browser’s storage settings before relying on this choice.",
            )}
          </p>
        )}
        <List>
          <Row
            title={t("Notice previews")}
            to="/settings/this-device?show=notices"
            meta={<ArrowRight size={16} aria-hidden />}
          />
          <Row
            title={t("Your access")}
            to="/settings/this-device?show=access"
            meta={<ArrowRight size={16} aria-hidden />}
          />
        </List>
      </Section>
      <LegacyErasure owner={!me.error && me.data?.role === "owner"} device={id} />
      {me.data?.role === "owner" && (
        <>
          <Section title={t("Anonymous usage counts")}>
            <SettingTarget name="usage-counts">
              <UsageChoice />
            </SettingTarget>
          </Section>
          <SettingTarget name="diagnostics" className="mb-10 last:mb-0 empty:hidden">
            <Diagnostics />
          </SettingTarget>
        </>
      )}
      <Section
        title={t("Saved on this device")}
        aside={
          <Button size="sm" onClick={() => update((n) => n + 1)}>
            {t("Refresh counts")}
          </Button>
        }
      >
        <p className="text-sm text-fg2">
          {t(
            "For this login in {name}. Clearing app or browser data can remove local work. Copies you shared or downloaded are separate.",
            { name: ws.name },
          )}
        </p>
        {status.state === "connecting" && !recordings ? (
          <p role="status" className="mt-2 text-sm text-fg2">
            {t("Reconnect to confirm this login before opening its local recordings.")}
          </p>
        ) : me.error ? (
          <ErrorNote error={me.error} onRetry={() => void me.refetch()} />
        ) : me.isPending ? (
          <Waiting rows={2} />
        ) : id && notes && recordings ? (
          <Local
            key={JSON.stringify([notes, meeting.scope, refresh])}
            notes={notes}
            meetings={meeting.scope}
            canManageRecordings={canManageRecordings}
          />
        ) : (
          <p>{t("Local counts are unavailable for this login.")}</p>
        )}
      </Section>
    </>
  );
}

type Counts = { drafts: number | null; notes: number | null; meetings: number | null };
function Local({
  notes,
  meetings,
  canManageRecordings,
}: {
  notes: string;
  meetings: string;
  canManageRecordings: () => boolean;
}) {
  const [counts, set] = useState<Counts>();
  const [managing, manage] = useState(false);
  const [changed, refreshMeetings] = useState(0);
  const keyFor = useDraftKeys();
  const [drafts] = useState(() => {
    try {
      return draftCount(keyFor);
    } catch {
      return null;
    }
  });
  const can = useCan();
  const chat = useHasAll(["conversations.list", "messages.list", "messages.send"]);
  const work = useHasAll(["tasks.board", "tasks.list", "tasks.create", "tasks.update"]);
  useEffect(() => {
    let done = false;

    void Promise.all([
      readBook(notes)
        .then((book) => book.notes.length)
        .catch(() => null),
      meetingCount(meetings).catch(() => null),
    ]).then(([notes, meetings]) => {
      if (!done) set({ drafts, notes, meetings });
    });
    return () => {
      done = true;
    };
  }, [drafts, notes, meetings, changed]);
  if (!counts) return <Waiting rows={2} />;
  const count = (n: number | null) => (
    <span className="nums text-base font-medium">{n ?? t("Unavailable")}</span>
  );
  return (
    <>
      <List>
        <Row
          lead={<Files size={17} aria-hidden />}
          title={t("Saved chat drafts")}
          sub={t("Includes Home and new conversations.")}
          meta={count(counts.drafts)}
          to={chat && can("conversations.list") ? "/chat" : undefined}
        />
        <Row
          lead={<Mic size={17} aria-hidden />}
          title={t("Saved meetings")}
          sub={t("Download or delete local recordings.")}
          meta={count(counts.meetings)}
          onOpen={() => canManageRecordings() && manage(true)}
        />
        <Row
          lead={<NotebookPen size={17} aria-hidden />}
          title={t("My notes")}
          sub={t("Review, export or delete local notes.")}
          meta={count(counts.notes)}
          to={work ? "/work/notes" : undefined}
        />
      </List>
      {managing && (
        <RecordingLibrary
          scope={meetings}
          canAct={canManageRecordings}
          close={() => manage(false)}
          removed={() => refreshMeetings((n) => n + 1)}
        />
      )}
    </>
  );
}
