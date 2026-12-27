import { useCallback } from "react";
import { t } from "@/i18n";
import { Button, store, useStore, type Store } from "@/kit";
import type { NewChatArea } from "./new-draft";
import { draftStore, useDraftKey } from "./drafts";

// The incoming prompt must not replace text or silently pick up attachments.
// Keep it off the address bar, browser history and disk until it is in a draft.
type Area = NewChatArea | "home";
type Offer = { key: string; words: string; file: boolean };
const offers = new WeakMap<object, Store<{ offer?: Offer }>>();
function forDraft(key: string) {
  const draft = draftStore(key);
  let incoming = offers.get(draft);
  if (!incoming) {
    incoming = store<{ offer?: Offer }>(null, {});
    offers.set(draft, incoming);
  }
  return incoming;
}

export function useOfferDraft(area: Area) {
  const key = useDraftKey(area);
  return useCallback(
    (words: string, options: { file?: boolean; review?: boolean } = {}) => {
      const source = draftStore(key);
      const incoming = forDraft(key);
      const current = source.get();
      if (
        options.review ||
        current.text ||
        current.files.length ||
        current.skill ||
        current.tool ||
        current.tab ||
        current.unsaved ||
        current.saved.some((s) => s.uncertain)
      ) {
        incoming.set({ offer: { key, words, file: Boolean(options.file) } });
        return false;
      }
      incoming.set({});
      source.set((d) => ({ ...d, text: words }));
      return true;
    },
    [key],
  );
}

export function DraftOffer({ area, after }: { area: Area; after: (file: boolean) => void }) {
  const key = useDraftKey(area);
  const incoming = forDraft(key);
  const { offer } = useStore(incoming);
  const source = draftStore(key);
  const { text, files, skill, tool, tab } = useStore(source);
  if (!offer || offer.key !== key) return null;
  const close = () => incoming.set({});
  const add = () => {
    if (incoming.get().offer !== offer) return;
    source.set((d) => ({ ...d, text: d.text ? d.text + "\n\n" + offer.words : offer.words }));
    close();
    after(offer.file);
  };
  return (
    <div className="my-2 flex min-w-0 flex-col gap-2 rounded-xl border border-line bg-surface p-3">
      <p className="text-sm font-medium">
        {text || files.length || skill || tool || tab
          ? t("Your current draft is unchanged.")
          : t("Review this question")}
      </p>
      <p className="max-h-32 overflow-auto text-sm whitespace-pre-wrap wrap-anywhere text-fg2" dir="auto">
        {offer.words}
      </p>
      <div className="flex flex-wrap justify-end gap-2">
        <Button size="sm" kind="ghost" onClick={close}>
          {t("Dismiss")}
        </Button>
        <Button size="sm" onClick={add}>
          {offer.file ? t("Add and choose a file") : t("Add to your draft")}
        </Button>
      </div>
    </div>
  );
}
