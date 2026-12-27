import { createContext } from "react";

/** A page can contribute a quotation to an unsent draft, never send a message of its own. */
export const AddQuote = createContext<((words: string) => void) | null>(null);
