import { useCall } from "@/engine";
import { t } from "@/i18n";
import { toast, toastError } from "@/kit";
import type { Input, Output } from "@/engine";
import { go } from "@/shell/router";

/** Whether a brought-in draft has a step or start that waits for an account, mailbox or folder. */
const needsChoice = (problems: Output<"workflows.import">["problems"]) =>
  problems.some(
    (p) =>
      p.severity === "error" &&
      (p.message === "This step needs an account." ||
        p.message === "This folder filter is incomplete." ||
        (p.code === "chosen_later" && /connection(_id)?$/.test(p.field ?? ""))),
  );

/** Workflows as files: to keep, to send to someone, to bring in. */
export function useFile() {
  const call = useCall();
  return {
    async save(id: string) {
      try {
        const f = await call("workflows.export", { id });
        const url = URL.createObjectURL(new Blob([JSON.stringify(f, null, 2)], { type: "application/json" }));
        const name = f.title.replace(/[^\p{L}\p{N} _-]+/gu, "").trim() || "workflow";
        Object.assign(document.createElement("a"), { href: url, download: `${name}.json` }).click();
        setTimeout(() => URL.revokeObjectURL(url), 10_000);
        toast({
          title: t("Workflow file made"),
          about: t("Account and mailbox choices are left out of the file. Your workflow here is unchanged."),
        });
      } catch (e) {
        toastError(e as Parameters<typeof toastError>[0]);
      }
    },
    async open(file: File) {
      let read: unknown;
      try {
        read = JSON.parse(await file.text());
      } catch {
        toast({ title: t("This file is not a workflow."), tone: "trouble" });
        return;
      }
      try {
        const w = await call("workflows.import", read as Input<"workflows.import">);
        go(`/workflows/${w.id}`);
        if (needsChoice(w.problems))
          toast({
            title: t("Choose accounts before publishing"),
            about: t(
              "Account choices do not come with an imported workflow. Choose your own in each step listed as a problem.",
            ),
            stay: true,
          });
      } catch (e) {
        toastError(e as Parameters<typeof toastError>[0]);
      }
    },
  };
}
