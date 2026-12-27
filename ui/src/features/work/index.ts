import { ListChecks, NotebookPen, Plus } from "lucide-react";
import { t } from "@/i18n";
import { defineFeature, finder, inUse } from "@/shell/feature";

export default defineFeature({
  id: "work",
  title: "Work",
  icon: ListChecks,
  group: "top",
  order: 30,
  path: "/work",
  keywords: ["tasks", "to do", "board", "delegate", "due"],
  needs: ["tasks.board", "tasks.list", "tasks.create", "tasks.update"],
  inUse: inUse("tasks.list", { limit: 1 }, (l) => l.length > 0),
  routes: { "/work": () => import("./screen"), "/work/notes": () => import("./notes") },
  panels: { task: () => import("./task-panel") },
  commands: [
    {
      id: "work.notes",
      title: "My notes",
      keywords: ["scratchpad", "private", "local", "later"],
      icon: NotebookPen,
      run: ({ go }) => go("/work/notes"),
    },
    {
      id: "work.new",
      title: "New task",
      keywords: ["todo", "delegate"],
      icon: Plus,
      run: ({ go }) => go("/work?new=1"),
    },
  ],
  find: [
    finder({
      title: "Tasks",
      op: "tasks.board",
      input: (search) => ({ search }),
      hits: ({ tasks }) =>
        tasks.map((x) => ({ id: x.id, title: x.title, sub: t("Task"), to: `/work?panel=task:${x.id}` })),
    }),
  ],
});
