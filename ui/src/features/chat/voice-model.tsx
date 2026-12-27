// A desktop picker returns a one-use number. No model bytes or paths enter
// the app page, the chat, or a connection to a different computer.
import { useLayoutEffect, useRef, useState } from "react";
import { useQueryClient } from "@tanstack/react-query";
import { FolderOpen } from "lucide-react";
import { useAction, useCurrentServer, useHas, useOp, useWorkspace } from "@/engine";
import { language, t } from "@/i18n";
import { Button, bytes } from "@/kit";

type Shell = {
  core?: {
    invoke: (
      name: "choose_voice_model" | "finish_voice_model",
      args: Record<string, string | boolean | number>,
    ) => Promise<number | null>;
  };
};

export function VoiceModel({ size }: { size: number }) {
  const server = useCurrentServer();
  const workspace = useWorkspace().id;
  const me = useOp("people.me", {}).data;
  const has = useHas("content.tool_add_file");
  const host = window.__CHAUSAR__;
  const invoke = (window.__TAURI__ as Shell | undefined)?.core?.invoke;
  const eligible =
    has &&
    host?.platform === "desktop" &&
    host.url === server.url &&
    host.token === server.token &&
    /^http:\/\/127\.0\.0\.1:[0-9]+$/.test(server.url) &&
    me?.role === "owner" &&
    !me.device_id &&
    !!invoke;
  return (
    <ModelActions
      key={JSON.stringify([server.id, workspace, eligible])}
      size={size}
      invoke={eligible ? invoke : undefined}
    />
  );
}

function ModelActions({ size, invoke }: { size: number; invoke?: NonNullable<Shell["core"]>["invoke"] }) {
  const workspace = useWorkspace().id;
  const server = useCurrentServer();
  const query = useQueryClient();
  const refresh = () => {
    for (const op of ["voice.local_status", "voice.status", "content.tools", "content.capabilities"]) {
      void query.invalidateQueries({ queryKey: [op, workspace] });
    }
  };
  const download = useAction("content.tool_install");
  const [pending, setPending] = useState(false);
  const [error, report] = useState("");
  const active = useRef<AbortSignal>(null);
  useLayoutEffect(() => {
    const controller = new AbortController();
    active.current = controller.signal;
    return () => controller.abort();
  }, [server.url, server.token, workspace]);

  const pick = async () => {
    const signal = active.current;
    if (!signal || signal.aborted || !invoke || pending || download.isPending) return;
    const target = { server: server.url, workspace };
    setPending(true);
    report("");
    try {
      const ticket = await invoke("choose_voice_model", { ...target, hindi: language() === "hi" });
      if (ticket === null) return;
      if (!Number.isSafeInteger(ticket)) throw "invalid";
      const install = !signal.aborted && !document.hidden;
      await invoke("finish_voice_model", { ...target, ticket, install });
      if (install && !signal.aborted) refresh();
    } catch (e) {
      if (!signal.aborted) {
        report(
          e === "invalid"
            ? t("Choose the original ggml-base.bin file for Whisper base.")
            : e === "busy"
              ? t("Finish other computer control or file selection first.")
              : e === "changed"
                ? t("The window or computer changed. Choose the file again.")
                : t("Could not add the speech model. Check the file and try again."),
        );
      }
    } finally {
      if (!signal.aborted) setPending(false);
    }
  };

  return (
    <>
      <p className="text-fg2">
        {t("For now, Chausar’s on-device transcription supports English only.")}{" "}
        {invoke && t("Already have ggml-base.bin? Choose it to install a local copy.")}
      </p>
      <div className="flex flex-wrap items-center gap-2">
        <Button
          size="sm"
          busy={download.isPending}
          disabled={pending}
          onClick={() => {
            report("");
            download.mutate({ name: "model:whisper-base", agree: true }, { onSuccess: refresh });
          }}
        >
          {t("Download it ({size})", { size: bytes(size) })}
        </Button>
        {invoke && (
          <Button
            size="sm"
            icon={FolderOpen}
            busy={pending}
            disabled={download.isPending}
            onClick={() => void pick()}
          >
            {t("Choose existing model")}
          </Button>
        )}
      </div>
      {error && (
        <p role="alert" className="text-fail">
          {error}
        </p>
      )}
    </>
  );
}
