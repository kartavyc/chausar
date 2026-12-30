import type { Dashboard, Page } from "@/contracts";
import { language } from "@/i18n";

export const reportInput = (id: string) => ({ id, language: language() });

/** Reports occupy one whole page. List responses omit the body but keep kind and ID. */
export const reportOf = (page?: Page) => page?.widgets?.find((w) => w.kind === "report");
export const hasReports = (board: Dashboard) => board.pages.some((page) => !!reportOf(page));
export const cardPage = (page: Page) => !reportOf(page);
export const firstCardPage = (board?: Dashboard) => String(board?.pages.findIndex(cardPage) ?? 0);

export function renderedReport(slot: unknown) {
  return slot &&
    typeof slot === "object" &&
    "version" in slot &&
    typeof slot.version === "number" &&
    "html" in slot &&
    typeof slot.html === "string"
    ? { version: slot.version, html: slot.html }
    : undefined;
}
