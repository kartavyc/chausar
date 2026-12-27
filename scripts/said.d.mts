export const LIST: string;
export const ROOT: string;
export const MIN_FIXED_LETTERS: number;
export function parts(text: string): { fixed: string[]; holes: string[] };
export function unrecognisable(text: string): string | null;
export function forAgents(text: string): boolean;
export type Entry = { text: string; crate: string; why?: string };
export function extract(root?: string): {
  kept: Entry[];
  left_out: Entry[];
  stats: { dynamic: number; sinks: Record<string, number> };
};
