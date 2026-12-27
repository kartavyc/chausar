import { FilePenLine } from "lucide-react";
import { useState } from "react";
import type { Agent } from "@/contracts";
import { asError, type EngineError, useCall, useHasAll } from "@/engine";
import { t } from "@/i18n";
import { Button, Dialog, ErrorNote, Field, Textarea, toast } from "@/kit";

type RulesFile = {
  name: "AGENTS.md" | "CLAUDE.md";
  exists: boolean;
  text: string;
  revision: string;
};
type RulesRequest = { id: string };
type RulesEdit = RulesRequest & { expected: string };

// Keep these typed until the contracts are regenerated with the engine.
declare module "@/contracts" {
  interface Ops {
    "agents.workspace_rules": { input: RulesRequest; output: RulesFile };
    "agents.save_workspace_rules": { input: RulesEdit & { text: string }; output: RulesFile };
    "agents.apply_workspace_rules": {
      input: RulesEdit & { expected_instructions: string };
      output: Agent;
    };
  }
}

export function WorkspaceRules({ agent, disabled }: { agent: Agent; disabled: boolean }) {
  const has = useHasAll([
    "agents.workspace_rules",
    "agents.save_workspace_rules",
    "agents.apply_workspace_rules",
  ]);
  const call = useCall();
  const [open, show] = useState(false);
  const [file, setFile] = useState<RulesFile>();
  const [draft, setDraft] = useState("");
  const [kept, keep] = useState<string>();
  const [reviewed, review] = useState<string>();
  const [busy, wait] = useState(false);
  const [problem, fail] = useState<EngineError>();
  const id = agent.id;
  const changed = file && draft !== file.text;
  const conflict = problem?.code === "conflict";

  if (!has) return null;

  async function load(preserve = true) {
    wait(true);
    fail(undefined);
    try {
      const latest = await call("agents.workspace_rules", { id });
      if (preserve && changed) keep(draft);
      setFile(latest);
      setDraft(latest.text);
      review(undefined);
    } catch (error) {
      fail(asError(error));
      setFile(undefined);
      if (preserve && changed) keep(draft);
    } finally {
      wait(false);
    }
  }
  async function save(file: RulesFile) {
    wait(true);
    fail(undefined);
    try {
      const saved = await call("agents.save_workspace_rules", { id, expected: file.revision, text: draft });
      setFile(saved);
      setDraft(saved.text);
      toast(t("Saved"));
    } catch (error) {
      fail(asError(error));
    } finally {
      wait(false);
    }
  }
  async function startReview() {
    wait(true);
    fail(undefined);
    try {
      const current = await call("agents.get", { id });
      review(current.instructions ?? "");
    } catch (error) {
      fail(asError(error));
    } finally {
      wait(false);
    }
  }
  async function apply(file: RulesFile, expected_instructions: string) {
    wait(true);
    fail(undefined);
    try {
      await call("agents.apply_workspace_rules", { id, expected: file.revision, expected_instructions });
      toast(t("Workspace instructions applied"));
      show(false);
    } catch (error) {
      fail(asError(error));
      review(undefined);
    } finally {
      wait(false);
    }
  }

  return (
    <>
      <Button
        size="sm"
        icon={FilePenLine}
        disabled={disabled}
        onClick={() => {
          setFile(undefined);
          setDraft("");
          keep(undefined);
          review(undefined);
          show(true);
          void load(false);
        }}
      >
        {t("Workspace instruction file")}
      </Button>
      {open && (
        <Dialog
          open
          onOpenChange={(value) => !busy && show(value)}
          title={
            reviewed === undefined
              ? t("Workspace instruction file")
              : t("Review instructions for {name}", { name: agent.name })
          }
          about={
            reviewed === undefined
              ? t(
                  "Save standing rules in the agent’s workspace. Use Review and apply when you want these words to guide future replies.",
                )
              : t("Applying replaces the saved instructions for this agent with the file text shown below.")
          }
          actions={
            reviewed === undefined ? (
              <>
                <Button disabled={busy} onClick={() => void load()}>
                  {t("Reload file")}
                </Button>
                {file && (
                  <>
                    <Button
                      disabled={busy || conflict || !!changed || !file.exists}
                      onClick={() => void startReview()}
                    >
                      {t("Review and apply")}
                    </Button>
                    <Button
                      kind="primary"
                      disabled={busy || conflict || !changed}
                      onClick={() => void save(file)}
                    >
                      {t("Save file")}
                    </Button>
                  </>
                )}
              </>
            ) : (
              <>
                <Button disabled={busy} onClick={() => review(undefined)}>
                  {t("Back")}
                </Button>
                <Button
                  kind="primary"
                  disabled={busy || disabled || !file || reviewed === file.text.trim()}
                  onClick={() => file && void apply(file, reviewed)}
                >
                  {t("Apply to {name}", { name: agent.name })}
                </Button>
              </>
            )
          }
        >
          <div className="space-y-3">
            {problem && <ErrorNote error={problem} />}
            {!file && busy && <p role="status">{t("Loading…")}</p>}
            {file && (
              <>
                <p className="text-sm text-mute wrap-anywhere" dir="ltr">
                  <bdi>
                    {agent.dir}/{file.name}
                  </bdi>
                </p>
                {reviewed === undefined ? (
                  <Field label={t("File text")}>
                    <Textarea
                      rows={12}
                      dir="auto"
                      value={draft}
                      readOnly={busy}
                      onChange={(e) => setDraft(e.target.value)}
                    />
                  </Field>
                ) : (
                  <>
                    <RuleText label={t("Saved version")} text={reviewed} />
                    <RuleText label={t("File text")} text={file.text.trim()} />
                  </>
                )}
              </>
            )}
            {kept !== undefined && reviewed === undefined && (
              <div className="space-y-2">
                <RuleText label={t("Your unsaved file edits")} text={kept} />
                {file && (
                  <Button
                    size="sm"
                    disabled={busy || !!changed}
                    onClick={() => {
                      setDraft(kept);
                      keep(undefined);
                    }}
                  >
                    {t("Use my draft")}
                  </Button>
                )}
              </div>
            )}
          </div>
        </Dialog>
      )}
    </>
  );
}

function RuleText({ label, text }: { label: string; text: string }) {
  return (
    <div className="rounded-lg border border-line bg-inner p-3">
      <p className="mb-1 text-sm font-medium">{label}</p>
      <p dir="auto" className="max-h-40 overflow-auto text-sm whitespace-pre-wrap wrap-anywhere">
        {text || t("Empty field")}
      </p>
    </div>
  );
}
