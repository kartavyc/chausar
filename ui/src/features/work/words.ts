import { t } from "@/i18n";
import { said } from "@/i18n/said";
import type { Task } from "@/contracts";
import { CircleSlash, Clock } from "lucide-react";
import type { StateWords } from "@/kit";

export const taskWords: StateWords = {
  todo: ["quiet", "To do"],
  waiting: ["quiet", "Waiting for another task", Clock],
  working: ["working", "Working"],
  stuck: ["needs", "Needs your help"],
  done: ["done", "Done"],
  failed: ["trouble", "Did not work"],
  cancelled: ["quiet", "Dropped", CircleSlash],
};

/** Older tasks put the title of an unfinished prerequisite in their explanation. */
const dependency = /^It needs "(.*)", which did not finish\.$/s;
export const isDependencyProblem = (problem: string) => dependency.test(problem);

export const needsActionReview = (task: Task & { review_required?: boolean }) =>
  task.review_required === true;

export function taskProblem(problem: string) {
  const match = problem.match(dependency);
  if (match?.[1]) return t("Waiting for {task} to finish.", { task: match[1] });
  if (problem === "This task needs a review of an action that may have happened.") return said(problem);
  return problem === "Choose an active agent in the original chat."
    ? t("Choose an active agent in the original chat.")
    : problem;
}

export function taskStep(state: Task["state"]) {
  switch (state) {
    case "failed":
    case "stuck":
      return t("Check the problem");
    case "waiting":
      return t("See what’s missing");
    case "working":
      return t("View progress");
    case "done":
      return t("Review result");
    default:
      return t("View task");
  }
}
