import { store } from "@/kit";

export type View = "canvas" | "list";
/** Canvas or list: one choice for the editor and for runs. */
export const viewing = store<{ view: View }>("workflow-editor", { view: "canvas" });
