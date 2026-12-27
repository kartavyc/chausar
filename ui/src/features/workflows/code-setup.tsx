import { useState } from "react";
import { useAction } from "@/engine";
import { t } from "@/i18n";
import { Button, Code, ErrorNote, Field, Textarea } from "@/kit";
import type { Config } from "./model";
import { Named, Part } from "./rows";

export default function CodeSetup({
  config: c,
  set,
  error,
}: {
  config: Config;
  set: (change: Config, field?: string) => void;
  error?: string;
}) {
  const attempt = useAction("workflows.code_try", { quiet: true });
  const [sample, setSample] = useState("{}");
  const [bad, setBad] = useState(false);
  return (
    <>
      <Part title={t("Values it gets")} hint={t("Available in the code as input.name.")}>
        <Named
          value={(c.input as Record<string, unknown>) ?? {}}
          onChange={(input) => set({ input }, "input")}
        />
      </Part>
      <Field
        label={t("Code")}
        error={error}
        hint={t("JavaScript. End with return. It cannot reach files, the internet or Chausar.")}
      >
        <Textarea
          spellCheck={false}
          maxRows={24}
          className="min-h-32 font-mono text-sm"
          value={(c.code as string) ?? ""}
          onChange={(e) => set({ code: e.target.value }, "code")}
        />
      </Field>
      <Field label={t("Try it with")} error={bad && t("This is not written correctly.")}>
        <Textarea
          className="font-mono text-sm"
          value={sample}
          onChange={(e) => setSample(e.target.value)}
          spellCheck={false}
        />
      </Field>
      <Button
        className="self-start"
        busy={attempt.isPending}
        onClick={() => {
          try {
            const input = JSON.parse(sample || "{}") as unknown;
            setBad(false);
            attempt.mutate({ code: String(c.code ?? ""), input });
          } catch {
            setBad(true);
          }
        }}
      >
        {t("Try the code")}
      </Button>
      {attempt.error && <ErrorNote error={attempt.error} />}
      {attempt.data && !attempt.error && (
        <>
          <Code value={attempt.data.result} />
          {attempt.data.logs.length > 0 && <Code value={attempt.data.logs.join("\n")} />}
        </>
      )}
    </>
  );
}
