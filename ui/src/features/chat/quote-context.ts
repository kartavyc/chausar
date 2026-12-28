import { createContext } from "react";
import type { CheckedQuote } from "./message-quote-range";

/** A page can contribute a quotation to an unsent draft, never send a message of its own. */
export const AddQuote = createContext<((words: string | CheckedQuote) => void | boolean) | null>(null);
