import { useEffect } from "react";
import { go } from "@/shell/router";

/** Old bookmarks should land on the same control in Settings. */
export default function ComputerBookmark() {
  useEffect(() => go("/settings/computer", { replace: true }), []);
  return null;
}
