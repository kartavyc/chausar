import { useEffect, useRef, useState } from "react";
import type { SpecialistIdea } from "@/contracts";
import { useEngine, useHas, useOp, useWorkspace } from "@/engine";
import { language, t } from "@/i18n";
import { Button, Checkbox, Dialog, Field, Select } from "@/kit";
import { sample } from "./sample";

type Preview = { file: string; items: string[] };

export function Examples({
  close,
  finish,
}: {
  close: () => void;
  finish: (ideas: SpecialistIdea[] | null) => void;
}) {
  const engine = useEngine();
  const ws = useWorkspace();
  const has = useHas("agents.suggest_specialists");
  const providers = useOp("providers.list", {}, { enabled: has });
  const [preview, setPreview] = useState<Preview>();
  const [reading, setReading] = useState(false);
  const [waiting, setWaiting] = useState(false);
  const [pick, setPick] = useState<string>();
  const [agreed, agree] = useState(false);
  const file = useRef<HTMLInputElement>(null);
  const pending = useRef<AbortController | null>(null);
  useEffect(() => () => pending.current?.abort(), []);

  const choices = (providers.data ?? [])
    .filter(
      (p) =>
        p.connected &&
        p.state === "ready" &&
        p.works_here !== false &&
        p.kind !== "program" &&
        !p.capabilities?.sessions &&
        !p.capabilities?.executes,
    )
    .flatMap((p) =>
      p.models.map((m) => ({
        value: JSON.stringify([p.id, p.account, p.base_url, m.id]),
        label: [p.name, p.account, m.name || m.id].filter(Boolean).join(" · "),
        provider: p,
        model: m.id,
      })),
    );
  const choice = choices.find((x) => x.value === pick);
  const examples = preview?.items ?? [];
  const enough = examples.length >= 5;

  async function load(source: File) {
    agree(false);
    setPreview(undefined);
    setReading(true);
    const items = await sample(source).catch(() => []);
    setPreview({ file: source.name, items });
    setReading(false);
  }
  async function ask() {
    if (!agreed || !choice || !enough || pending.current) return;
    const { provider, model } = choice;
    const controller = new AbortController();
    pending.current = controller;
    setWaiting(true);
    // Never put private examples in a query key, mutation cache or a retry queue.
    const result = await engine
      .call(
        "agents.suggest_specialists",
        {
          examples,
          consent: agreed,
          hindi: language() === "hi",
          provider_id: provider.id,
          model,
          expected_account: provider.account,
          expected_address: provider.base_url,
        },
        { workspace: ws.id, signal: controller.signal },
      )
      .catch(() => []);
    if (!controller.signal.aborted) finish(result);
  }

  return (
    <Dialog
      open
      onOpenChange={(o) => !o && close()}
      title={t("Preview recent requests")}
      about={t(
        "Choose a Codex, Claude Code or Gemini history file you have permission to use. Chausar reads only this file on your device.",
      )}
      actions={
        <>
          <Button className="mr-auto" kind="ghost" onClick={close}>
            {t("Skip")}
          </Button>
          <Button onClick={() => finish(null)}>{t("Use templates instead")}</Button>
        </>
      }
    >
      <div className="flex flex-col gap-3 wrap-anywhere">
        <p className="text-sm text-fg2">
          {t(
            "Up to 10 recent requests, 400 characters each. We check the last 256 KB of a JSONL file or a JSON file up to 256 KB.",
          )}
        </p>
        <input
          ref={file}
          type="file"
          hidden
          accept=".json,.jsonl"
          onChange={(e) => {
            const source = e.currentTarget.files?.[0];
            e.currentTarget.value = "";
            if (source) void load(source);
          }}
        />
        <Button
          className="self-start"
          disabled={waiting}
          busy={reading}
          onClick={() => file.current?.click()}
        >
          {t("Choose history file")}
        </Button>
        {preview && (
          <>
            <p role="status" className="font-medium">
              <bdi>{preview.file}</bdi> · {t("{n} requests on this device", { n: examples.length })}
            </p>
            {!enough && (
              <p>{t("We need 5 different requests for suggestions. Try another file or use a template.")}</p>
            )}
            {examples.length > 0 && (
              <p>{t("Remove anything private. Only the requests left here can go to the AI.")}</p>
            )}
            <ol className="divide-y divide-line">
              {examples.map((text, i) => (
                <li key={text} className="flex items-start gap-2 py-2">
                  <span className="min-w-0 flex-1" dir="auto">
                    {text}
                  </span>
                  <Button
                    size="sm"
                    kind="ghost"
                    aria-label={t("Remove request {n}", { n: i + 1 })}
                    disabled={waiting}
                    onClick={() => {
                      agree(false);
                      setPreview({ ...preview, items: examples.filter((x) => x !== text) });
                    }}
                  >
                    {t("Remove")}
                  </Button>
                </li>
              ))}
            </ol>
            {enough &&
              (has && choices.length ? (
                <>
                  <Field label={t("AI for these suggestions")}>
                    <Select
                      value={choice?.value}
                      options={choices}
                      disabled={waiting}
                      onChange={(v) => {
                        setPick(v);
                        agree(false);
                      }}
                    />
                  </Field>
                  {choice && (
                    <>
                      <p className="text-sm text-fg2">
                        {[
                          choice.provider.name,
                          choice.provider.account,
                          choice.provider.base_url,
                          choice.model,
                        ]
                          .filter(Boolean)
                          .join(" · ")}
                      </p>
                      <p>
                        {t(
                          "Your Chausar server will pass these examples to this AI once, without tools. The provider may keep them and charge for the answer.",
                        )}
                      </p>
                      <Checkbox
                        checked={agreed}
                        disabled={waiting}
                        onChange={agree}
                        label={t("I agree to share these {n} requests with {ai}.", {
                          n: examples.length,
                          ai: choice.label,
                        })}
                      />
                      <Button
                        kind="primary"
                        className="self-start"
                        disabled={!agreed}
                        busy={waiting}
                        onClick={() => void ask()}
                      >
                        {t("Send and suggest")}
                      </Button>
                    </>
                  )}
                </>
              ) : (
                <p>
                  {t(
                    "No connected AI can do this without tools. Use a template or connect a model API in AI settings.",
                  )}
                </p>
              ))}
          </>
        )}
      </div>
    </Dialog>
  );
}
