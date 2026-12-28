import { useEffect, useLayoutEffect, useRef, useState } from "react";
import {
  actOnDeviceRecording,
  type DeviceRecording,
  listDeviceRecordings,
  LocalRecordingError,
} from "@/features/chat/meeting-store";
import { duration } from "@/features/chat/meeting-recorder";
import { waveFromPCM } from "@/features/chat/voice";
import { locale, t } from "@/i18n";
import { Button, Dialog, List, Row, Waiting } from "@/kit";

function label(item: DeviceRecording) {
  return item.title || t("Meeting");
}

function details(item: DeviceRecording) {
  return [
    new Date(item.started).toLocaleString(locale(), { dateStyle: "medium", timeStyle: "short" }),
    duration(item.bytes),
    !item.finished && t("Interrupted"),
  ]
    .filter(Boolean)
    .join(" · ");
}

export function RecordingLibrary({
  scope,
  canAct,
  close,
  removed,
}: {
  scope: string;
  canAct: () => boolean;
  close: () => void;
  removed: () => void;
}) {
  const [list, setList] = useState<Awaited<ReturnType<typeof listDeviceRecordings>>>();
  const [loadFailed, setLoadFailed] = useState(false);
  const [reload, refresh] = useState(0);
  const [item, review] = useState<DeviceRecording>();
  const [confirm, ask] = useState(false);
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState("");
  const [deleted, setDeleted] = useState(false);
  const pending = useRef<AbortController>(null);

  useLayoutEffect(() => () => pending.current?.abort(), []);
  useEffect(() => {
    let closed = false;
    void listDeviceRecordings(scope).then(
      (result) => {
        if (!closed) setList(result);
      },
      () => {
        if (!closed) setLoadFailed(true);
      },
    );
    return () => {
      closed = true;
    };
  }, [scope, reload]);

  function retry() {
    setList(undefined);
    setLoadFailed(false);
    refresh((n) => n + 1);
  }

  function select(next?: DeviceRecording) {
    review(next);
    ask(false);
    setProblem("");
    setDeleted(false);
  }

  async function act(action: "export" | "remove") {
    if (!item || pending.current || !canAct()) return;
    const request = new AbortController();
    pending.current = request;
    setBusy(true);
    setProblem("");
    try {
      const pcm = await actOnDeviceRecording(scope, item, action, request.signal);
      if (request.signal.aborted || !canAct()) return;
      if (pcm) {
        const href = URL.createObjectURL(waveFromPCM(pcm));
        try {
          Object.assign(document.createElement("a"), {
            href,
            download: `meeting-${item.started}.wav`,
          }).click();
        } finally {
          setTimeout(() => URL.revokeObjectURL(href), 30_000);
        }
      } else {
        select();
        setDeleted(true);
        retry();
        removed();
      }
    } catch (error) {
      if (request.signal.aborted || !canAct()) return;
      if (error instanceof LocalRecordingError && error.issue === "changed") {
        select();
        retry();
        setProblem(t("This recording changed or is missing. Check the list again."));
      } else if (error instanceof LocalRecordingError && error.issue === "audio") {
        setProblem(t("The saved audio is incomplete or damaged. You can still delete the recording."));
      } else {
        ask(false);
        setProblem(t("Could not finish. Check this device’s storage and try again."));
      }
    } finally {
      if (!request.signal.aborted) setBusy(false);
      pending.current = null;
    }
  }

  return (
    <Dialog
      open
      onOpenChange={(open) => !open && close()}
      title={t("Meeting recordings")}
      about={item ? undefined : t("Recordings saved by this login in this workspace on this device.")}
      actions={
        item &&
        (confirm ? (
          <>
            <Button key="cancel" autoFocus disabled={busy} onClick={() => ask(false)}>
              {t("Cancel")}
            </Button>
            <Button kind="danger" busy={busy} onClick={() => void act("remove")}>
              {t("Delete permanently")}
            </Button>
          </>
        ) : (
          <>
            <Button key="back" autoFocus disabled={busy} onClick={() => select()}>
              {t("Back")}
            </Button>
            <Button disabled={busy} onClick={() => ask(true)}>
              {t("Delete recording")}
            </Button>
            <Button kind="primary" busy={busy} onClick={() => void act("export")}>
              {t("Download WAV")}
            </Button>
          </>
        ))
      }
    >
      {problem && (
        <p role="alert" className="mb-2 text-sm text-fail">
          {problem}
        </p>
      )}
      {deleted && (
        <p role="status" className="mb-2 text-sm">
          {t("Recording deleted from this device.")}
        </p>
      )}
      {item ? (
        <>
          <h3 className="font-medium wrap-anywhere">{label(item)}</h3>
          <p className="text-sm text-fg2">{details(item)}</p>
          <p className="mt-3 text-sm">
            {confirm
              ? t("Permanently delete this recording and its local notes?")
              : t("Download a WAV copy of the saved audio.")}
          </p>
        </>
      ) : loadFailed ? (
        <>
          <p role="alert" className="mb-2 text-sm text-fail">
            {t("Cannot open local storage. Allow site data and try again.")}
          </p>
          <Button onClick={retry}>{t("Retry")}</Button>
        </>
      ) : !list ? (
        <Waiting rows={2} />
      ) : (
        <>
          {list.unreadable && (
            <p role="alert" className="text-sm text-fail">
              {t("Some recording details are damaged and could not be read.")}
            </p>
          )}
          {list.items.length ? (
            <List>
              {list.items.map((entry) => (
                <Row key={entry.id} title={label(entry)} sub={details(entry)} onOpen={() => select(entry)} />
              ))}
            </List>
          ) : !list.unreadable ? (
            <p>{t("No recordings on this device.")}</p>
          ) : null}
        </>
      )}
    </Dialog>
  );
}
