/** How speech is written down, what is missing, and the step that makes it ready. */
import { useState } from "react";
import { useAction, useOp, useCurrentServer } from "@/engine";
import { t, tn } from "@/i18n";
import { Button, Segmented, Spinner, Switch, confirm, useStore } from "@/kit";
import { useMay } from "@/shell/role";
import { listenIn, speechLanguage, type SpeechLanguage } from "./voice";
import { VoiceModel } from "./voice-model";
import { DictationLanguage } from "./speech-language";

export function VoiceSetup({
  call,
  checking,
}: {
  checking?: boolean;
  call?: { language: SpeechLanguage; setLanguage: (language: SpeechLanguage) => void };
}) {
  const saved = useStore(speechLanguage).value;
  const language = call?.language ?? saved;
  const server = useCurrentServer();
  const host = new URL(server.url).hostname;
  const local =
    (server.url === window.__CHAUSAR__?.url || server.url === window.location.origin) &&
    /^(localhost|127\.0\.0\.1|\[::1\])$/.test(host);
  const status = useOp("voice.status", {});
  const setup = useAction("voice.setup");
  const mayRemove = useMay("voice.recordings_remove");
  const maySet = useMay("voice.setup");
  const remove = useAction("voice.recordings_remove");
  const [asking, setAsking] = useState(false);
  const s = status.data;
  if (!s) return <Spinner label={t("Loading")} />;
  if (!maySet) return <p className="text-sm text-fg2">{t("Only the owner can set up speaking here.")}</p>;
  const choose = (v: "this_computer" | "openai") => {
    if (v === "openai") return setAsking(true);
    setAsking(false);
    setup.mutate({ listen: v });
  };
  return (
    <div
      className={
        call
          ? "flex w-full max-w-md flex-col gap-3 text-sm"
          : "flex w-80 max-w-full flex-col gap-3 p-1 text-sm"
      }
    >
      {!call && <h2 className="font-semibold">{t("Speaking to Chausar")}</h2>}
      {!call && <DictationLanguage value={language} />}
      {!local && <p className="text-fg2">{t("Audio goes to {host} for transcription.", { host })}</p>}
      <Segmented
        label={t("Where speech is written down")}
        value={asking ? "openai" : s.listen}
        onChange={choose}
        options={[
          { value: "this_computer", label: local ? t("This computer") : t("Workspace server") },
          { value: "openai", label: "OpenAI" },
        ]}
      />
      {asking ? (
        <div className="flex flex-col gap-2">
          <p className="text-fg2">
            {!local
              ? t("OpenAI transcribes your voice. Charges apply.")
              : t(
                  "Your voice is sent to OpenAI to be written down, and OpenAI charges about US$0.006 a minute. Recordings never leave this computer otherwise.",
                )}
          </p>
          <div className="flex gap-2">
            <Button
              size="sm"
              kind="primary"
              busy={setup.isPending}
              onClick={() =>
                setup.mutate({ listen: "openai", agree_outside: true }, { onSuccess: () => setAsking(false) })
              }
            >
              {t("Send my voice to OpenAI")}
            </Button>
            <Button size="sm" kind="ghost" onClick={() => setAsking(false)}>
              {t("Cancel")}
            </Button>
          </div>
        </div>
      ) : (
        <>
          {s.leaves && <p className="text-fg2">{t(s.leaves)}</p>}
          {!s.hindi && listenIn(language) === "hi" ? (
            <div className="flex flex-col items-start gap-2">
              <p className="text-fg2">
                {t("For now, Chausar’s on-device transcription supports English only.")}
              </p>
              <Button
                size="sm"
                disabled={checking}
                onClick={() => {
                  speechLanguage.set({ value: "en" });
                  call?.setLanguage("en");
                }}
              >
                {t("Use English for dictation")}
              </Button>
            </div>
          ) : s.ready ? (
            <p className="text-fg2">
              {t(
                s.hindi
                  ? "Ready. Press the microphone and speak."
                  : "Ready. Press the microphone and speak English.",
              )}
            </p>
          ) : (
            <ul className="flex flex-col gap-3">
              {s.missing.map((m) => (
                <li key={m.what} className="flex flex-col gap-1.5">
                  <span className="font-medium">{t(m.what)}</span>
                  <span className="text-fg2">
                    {m.step ===
                    "Download it once: 148 MB from Hugging Face, MIT licence, checked against its published checksum."
                      ? t(
                          "The 148 MB download comes from Hugging Face under the MIT licence. Chausar verifies the file before installing it.",
                        )
                      : t(m.step)}
                  </span>
                  {m.fix_op === "content.tool_install" &&
                    (m.fix_input as { name?: string } | null)?.name === "model:whisper-base" && (
                      <VoiceModel size={m.size_bytes ?? 0} />
                    )}
                </li>
              ))}
            </ul>
          )}
        </>
      )}
      <Switch
        checked={s.keep}
        onChange={(keep) => setup.mutate({ keep })}
        label={t("Keep recordings")}
        hint={t("Otherwise each one is deleted as soon as it is text.")}
      />
      {s.kept > 0 && mayRemove && (
        <Button
          size="sm"
          kind="ghost"
          className="self-start"
          onClick={() =>
            void confirm({
              title: tn(s.kept, "Delete the kept recording?", "Delete {n} kept recordings?"),
              about: t("They go for good."),
              action: t("Delete"),
              danger: true,
            }).then((yes) => yes && remove.mutate({}))
          }
        >
          {tn(s.kept, "Delete the kept recording", "Delete {n} kept recordings")}
        </Button>
      )}
    </div>
  );
}
