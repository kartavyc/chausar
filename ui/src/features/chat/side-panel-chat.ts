import { match, usePlace } from "@/shell/router";

export function usePanelChat() {
  const { path, query } = usePlace();
  const id = match("/chat/:id", path)?.id;
  return id && id !== "new" && id !== "people" && query.get("compact") !== "1" ? id : undefined;
}
