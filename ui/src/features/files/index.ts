import { FolderOpen, SquareTerminal } from "lucide-react";
import { defineFeature, finder, inUse } from "@/shell/feature";

/** The workspace's files: real folders on this computer, with versions, trash and a terminal. */
export default defineFeature({
  id: "files",
  title: "Files",
  icon: FolderOpen,
  group: "run",
  order: 60,
  path: "/files",
  keywords: [
    "documents",
    "folders",
    "uploads",
    "downloads",
    "terminal",
    "versions",
    "trash",
    "zip",
    "earlier",
    "snapshot",
    "git",
    "changes",
    "linked",
  ],
  needs: ["files.list", "files.preview", "files.write"],
  // The agents' own folder is there from the start, so it does not count.
  inUse: inUse("files.list", {}, (l) => l.some((e) => e.path !== "Agents")),
  commands: [
    {
      id: "files.terminals",
      title: "Terminals",
      keywords: ["process", "terminal", "shell", "command", "background"],
      icon: SquareTerminal,
      needs: ["terminals.get", "terminals.list"],
      run: ({ go }) => go("/files?terminal=open"),
    },
  ],
  routes: { "/files": () => import("./screen"), "/files/agent/results": () => import("./agent-results") },
  panels: { file: () => import("./file-panel"), "workspace-files": () => import("./workspace-files-panel") },
  find: [
    finder({
      title: "Files",
      op: "files.search",
      input: (text) => ({ query: text, limit: 8 }),
      hits: (out) =>
        out.map((h) => ({
          id: h.file.id,
          title: h.file.name,
          sub: h.file.path,
          to: `/files?path=${encodeURIComponent(h.file.path.split("/").slice(0, -1).join("/"))}&file=${h.file.id}`,
        })),
    }),
  ],
});
