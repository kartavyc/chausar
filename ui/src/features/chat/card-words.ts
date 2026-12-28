import type { CardKind } from "@/engine";

export const cardWords: Record<CardKind, string> = {
  approval: "Request",
  object: "Record",
  workflow: "Workflow",
  dashboard: "Dashboard",
  asset: "Image or video",
  receipt: "Receipt",
  task: "Task",
  connection: "Connection",
  package: "Marketplace",
  playbook: "Playbook",
  agent: "Agent",
  skill: "Skill",
  routine: "Routine",
  side_result: "Result from a side chat",
};
