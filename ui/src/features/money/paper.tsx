/** The paper of an invoice or credit note: what it still lacks before it is issued, and its PDF after. */
import { useAction, useOp } from "@/engine";
import { t } from "@/i18n";
import { Button } from "@/kit";
import { go } from "@/shell/router";

/** What the engine says a record lacks, in the person's language. A line it does not know is shown as it came. */
const LACKS: Record<string, () => string> = {
  "Who the payment came from": () => t("Who the payment came from"),
  "The customer's name": () => t("The customer's name"),
  "An invoice number": () => t("An invoice number"),
  "An invoice number of at most 16 letters, numbers, hyphens or slashes": () =>
    t("An invoice number of at most 16 letters, numbers, hyphens or slashes"),
  "The date of issue": () => t("The date of issue"),
  "Your business address (Settings)": () => t("Your business address (Settings)"),
  "The customer's address": () => t("The customer's address"),
  "Your GSTIN": () => t("Your GSTIN"),
  "Your tax number": () => t("Your tax number"),
  "Place of supply": () => t("Place of supply"),
  "The customer's GSTIN, or a note that they have none (needed above ₹50,000)": () =>
    t("The customer's GSTIN, or a note that they have none (needed above ₹50,000)"),
  "An HSN or SAC code on each line": () => t("An HSN or SAC code on each line"),
  "Whether tax is payable on reverse charge": () => t("Whether tax is payable on reverse charge"),
};

/** What the engine says about a file it gives back, in the person's language. */
const NOTES: Record<string, () => string> = {
  "This file had been put in the trash. It is back.": () =>
    t("This file had been put in the trash. It is back."),
  "The file had been changed. The version that was issued is back.": () =>
    t("The file had been changed. The version that was issued is back."),
};
const NO_BROWSER =
  "There is no browser on this computer to print with, so this is the web page version of the document, not a PDF. Open it in a browser and print it, or use a computer that has Chrome.";

/** On a draft: what the printed invoice would be missing, so it can be filled in before it is issued. */
export function PaperCheck({ id }: { id: string }) {
  const check = useOp("money.document_check", { id }, { topics: ["money", "objects"] });
  const missing = check.data?.missing ?? [];
  if (missing.length === 0) return null;
  return (
    <section aria-label={t("What the paper lacks")} className="rounded-md border border-line p-3">
      <p className="font-medium">{t("The printed invoice would lack:")}</p>
      <ul className="mt-1 list-disc ps-5 text-mute">
        {missing.map((m) => (
          <li key={m}>{LACKS[m]?.() ?? m}</li>
        ))}
      </ul>
    </section>
  );
}

/** After issuing: the PDF kept in Files. It was made when the document was issued; asking again gives the same file. */
export function PaperFile({ id }: { id: string }) {
  const file = useAction("money.document_file", {
    onSuccess: (f) => {
      // Without a browser to print with it is a web page, and the note says so: stay and read it.
      if (f.format !== "pdf") return;
      const folder = f.path.split("/").slice(0, -1).join("/");
      go(`/files?path=${encodeURIComponent(folder)}&file=${f.file_id}`);
    },
  });
  return (
    <>
      <Button busy={file.isPending} onClick={() => file.mutate({ id })}>
        {t("Open the PDF in Files")}
      </Button>
      {file.data?.note && (
        <p className="basis-full text-mute">
          {file.data.note === NO_BROWSER
            ? t(
                "There is no browser on this computer to print with, so this is the web page version of the document, not a PDF. Open it in a browser and print it, or use a computer that has Chrome.",
              )
            : (NOTES[file.data.note]?.() ?? file.data.note)}
        </p>
      )}
    </>
  );
}
