import { FilePenLine } from "lucide-react";
import { useState } from "react";
import type { Agent, Output } from "@/contracts";
import { asError, EngineError, useCall, useHasAll } from "@/engine";
import { t } from "@/i18n";
import { Button, Dialog, ErrorNote, Field, Textarea, toast } from "@/kit";

type RulesFile = Output<"agents.workspace_rules">;

// Textareas expose LF even when a Windows editor saved CRLF. Compare what the owner sees
// and use the reviewed file’s line endings when saving an edit.
function editorText(text: string) {
  return text.replace(/\r\n?/g, "\n");
}

function diskText(original: string, draft: string) {
  return original.includes("\r\n") && !/[\r\n]/.test(original.replaceAll("\r\n", ""))
    ? draft.replaceAll("\n", "\r\n")
    : draft;
}

// Match the engine's str::trim before showing what will be assigned.
function assignedText(text: string) {
  return text.replace(/^\p{White_Space}+/u, "").replace(/(\P{White_Space})\p{White_Space}+$/u, "$1");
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
  const changed = file && draft !== editorText(file.text);
  const candidate = file && assignedText(file.text);
  const conflict = problem?.code === "conflict";

  if (!has) return null;

  async function load(preserve = true) {
    wait(true);
    fail(undefined);
    try {
      const latest = await call("agents.workspace_rules", { id });
      if (preserve && changed) keep(draft);
      setFile(latest);
      setDraft(editorText(latest.text));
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
      const saved = await call("agents.save_workspace_rules", {
        id,
        expected: file.revision,
        text: diskText(file.text, draft),
      });
      setFile(saved);
      setDraft(editorText(saved.text));
      toast(t("Saved"));
    } catch (error) {
      fail(asError(error));
    } finally {
      wait(false);
    }
  }
  async function startReview(file: RulesFile) {
    wait(true);
    fail(undefined);
    try {
      const [current, latest] = await Promise.all([
        call("agents.get", { id }),
        call("agents.workspace_rules", { id }),
      ]);
      if (latest.revision !== file.revision) {
        throw new EngineError({
          code: "conflict",
          message: t("The workspace instruction file changed. Reload it to review the latest version."),
        });
      }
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
                      onClick={() => void startReview(file)}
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
                  disabled={busy || disabled || !file || reviewed === candidate}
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
                  <>
                    <p className="text-sm text-mute">
                      {!file.exists
                        ? t("Saving creates this file.")
                        : candidate === (agent.instructions ?? "")
                          ? t("The saved file matches this agent’s current instructions.")
                          : t("The saved file differs from this agent’s current instructions.")}
                    </p>
                    <Field label={t("File text")}>
                      <Textarea
                        rows={12}
                        dir="auto"
                        value={draft}
                        readOnly={busy}
                        onChange={(e) => setDraft(e.target.value)}
                      />
                    </Field>
                  </>
                ) : (
                  <>
                    <RuleText label={t("Saved version")} text={reviewed} />
                    <RuleText label={t("File text")} text={candidate ?? ""} />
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
