import { createContext } from "react";
import type { CheckedQuote } from "./message-quote-range";

export type QuoteTarget = { replyTo?: string };

/** A page can contribute a quotation to an unsent draft, never send a message of its own. */
export const AddQuote = createContext<
  ((words: string | CheckedQuote, target?: QuoteTarget) => void | boolean) | null
>(null);
