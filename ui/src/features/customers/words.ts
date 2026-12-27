import type { StateWords } from "@/kit";

export const WORDS = {
  active: ["done", "Active"],
  paused: ["quiet", "Paused"],
  churned: ["quiet", "Gone"],
} satisfies StateWords;

/** A stored number (`+919800000001`) the way people write it: `+91 98000 00001`. Others are left as they are. */
export const phone = (v: string) => {
  const m = /^\+91(\d{5})(\d{5})$/.exec(v);
  return m ? `+91 ${m[1]} ${m[2]}` : v;
};
