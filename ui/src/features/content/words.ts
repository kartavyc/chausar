import { CircleCheck, Clock, Eye, Pencil } from "lucide-react";
import type { StateWords } from "@/kit";

export const projectWords: StateWords = {
  draft: ["quiet", "Draft", Pencil],
  in_review: ["needs", "Waiting for review", Eye],
  changes_requested: ["needs", "Changes asked for", Pencil],
  approved: ["done", "Approved", CircleCheck],
  archived: ["quiet", "Archived"],
};

export const generationWords: StateWords = {
  queued: ["quiet", "In line", Clock],
  submitted: ["working", "Being made"],
  done: ["done", "Done", CircleCheck],
  failed: ["trouble", "Did not work"],
  uncertain: ["trouble", "Not sure it was made"],
  cancelled: ["quiet", "Cancelled"],
};

export const renderWords: StateWords = {
  queued: ["quiet", "In line", Clock],
  rendering: ["working", "Being made"],
  done: ["done", "Ready", CircleCheck],
  failed: ["trouble", "Did not work"],
  cancelled: ["quiet", "Stopped"],
};
