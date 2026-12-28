import { Download, FileText } from "lucide-react";
import { useRef, useState } from "react";
import type { Agent } from "@/contracts";
import { useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { Button, Dialog, Field, Menu, Textarea } from "@/kit";
import { useOwner } from "@/shell/role";
import { checkText } from "./exchange";
import { InstructionHistory } from "./instruction-history";
import { WorkspaceRules } from "./workspace-rules";

type Review = { file: string; original: string; text: string };
const limit = 64 * 1024;

function validate(text: string) {
  if (new Blob([text]).size > limit) throw new Error(t("Choose a text file up to 64 KB."));
  if (!text.trim() || /[\p{Cc}\u202a-\u202e\u2066-\u2069]/u.test(text.replace(/[\t\n\r]/g, "")))
    throw new Error(t("Use plain text without hidden controls."));
  checkText(text);
}

/** Imported files stay local and inert until the owner reviews the exact text. */
export function InstructionFile({
  agent,
  disabled,
  apply,
  onRestored,
}: {
  agent: Agent;
  disabled: boolean;
  apply: (text: string, original: string) => void;
  onRestored: () => void;
}) {
  const ws = useWorkspace();
  const owner = useOwner();
  const picker = useRef<HTMLInputElement>(null);
  const [reading, setReading] = useState(false);
  const [problem, setProblem] = useState("");
  const [review, setReview] = useState<Review>();
  const saved = agent.instructions ?? "";
  if (!owner || agent.workspace_id !== ws.id || agent.state === "archived") return null;
  const busy = reading || disabled;
  async function read(file: File) {
    setReading(true);
    setProblem("");
    try {
      if (!/\.(md|txt)$/i.test(file.name) || file.size > limit)
        throw new Error(t("Choose a text file up to 64 KB."));
      const bytes = await file.arrayBuffer();
      const text = new TextDecoder("utf-8", { fatal: true }).decode(bytes).replace(/\r\n?/g, "\n").trim();
      validate(text);
      setReview({ file: file.name, original: saved, text });
    } catch (error) {
      setProblem(
        error instanceof Error && !(error instanceof TypeError) && !(error instanceof DOMException)
          ? error.message
          : t("The file could not be read."),
      );
    } finally {
      setReading(false);
    }
  }
  function download(name: string) {
    setProblem("");
    try {
      checkText(saved);
      const href = URL.createObjectURL(new Blob([saved], { type: "text/markdown;charset=utf-8" }));
      const a = document.createElement("a");
      a.href = href;
      a.download = name;
      a.click();
      window.setTimeout(() => URL.revokeObjectURL(href), 30000);
    } catch {
      setProblem(t("Check your instructions for sign-in details before downloading."));
    }
  }
  const changed = review && review.original !== saved;
  function accept() {
    if (!review || changed || busy) return;
    try {
      validate(review.text);
    } catch (e) {
      setProblem(e instanceof Error ? e.message : t("The file could not be read."));
      return;
    }
    apply(review.text.trim(), review.original);
    setReview(undefined);
    setProblem("");
  }
  return (
    <div className="mt-2 flex flex-wrap items-center gap-2">
      <input
        type="file"
        ref={picker}
        hidden
        accept=".md,.txt"
        aria-label={t("Choose instructions")}
        onChange={(e) => {
          const f = e.currentTarget.files?.[0];
          e.currentTarget.value = "";
          if (f && !busy) void read(f);
        }}
      />
      <Button
        size="sm"
        icon={FileText}
        busy={reading}
        disabled={busy}
        onClick={() => picker.current?.click()}
      >
        {t("Read from file")}
      </Button>
      <WorkspaceRules agent={agent} disabled={busy || !!review} />
      <InstructionHistory agent={agent} disabled={busy || !!review} onRestored={onRestored} />
      {!!saved && (
        <Menu
          label={t("Download instructions")}
          trigger={
            <Button size="sm" icon={Download} disabled={busy}>
              {t("Download instructions")}
            </Button>
          }
          items={["AGENTS.md", "CLAUDE.md"].map((name) => ({ label: name, onSelect: () => download(name) }))}
        />
      )}
      {!review && problem && (
        <p role="alert" className="text-sm">
          {problem}
        </p>
      )}
      {review && (
        <Dialog
          open
          onOpenChange={(v) => {
            if (!v) {
              setReview(undefined);
              setProblem("");
            }
          }}
          title={t("Review instructions for {name}", { name: agent.name })}
          about={t(
            "Only the words you save guide future replies. This file stays on your device. Tools and access stay the same.",
          )}
          actions={
            <>
              <Button
                onClick={() => {
                  setReview(undefined);
                  setProblem("");
                }}
              >
                {t("Cancel")}
              </Button>
              <Button
                kind="primary"
                disabled={busy || changed || !review.text.trim() || review.text.trim() === saved}
                onClick={accept}
              >
                {t("Save instructions")}
              </Button>
            </>
          }
        >
          <div className="flex flex-col gap-3">
            <p className="text-sm text-mute wrap-anywhere">
              <bdi>{ws.name}</bdi> · <bdi>{review.file}</bdi>
            </p>
            <div className="rounded-lg border border-line bg-inner p-3">
              <p className="mb-1 text-sm font-medium">{t("Saved version")}</p>
              <p dir="auto" className="max-h-28 overflow-auto text-sm whitespace-pre-wrap wrap-anywhere">
                {saved || t("Empty field")}
              </p>
            </div>
            <Field label={t("New instructions")}>
              <Textarea
                rows={8}
                dir="auto"
                value={review.text}
                onChange={(e) => {
                  setReview({ ...review, text: e.target.value });
                  setProblem("");
                }}
              />
            </Field>
            {changed && (
              <p role="alert">
                {t("The saved instructions changed. Copy your edits before reopening this file.")}
              </p>
            )}
            {!changed && review.text.trim() === saved && (
              <p role="status">{t("These instructions are already saved.")}</p>
            )}
            {problem && <p role="alert">{problem}</p>}
          </div>
        </Dialog>
      )}
    </div>
  );
}
