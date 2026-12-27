import type { WorkflowEdge, WorkflowDataPortType, WorkflowField } from "@/contracts";
import { t } from "@/i18n";
import type { Config, Step } from "./model";

const types = ["text", "image", "file"] as const;
export type DataPortType = WorkflowDataPortType;
export type { WorkflowEdge };

export const dataLabel = (type: DataPortType) =>
  ({ text: t("Text"), image: t("Image"), file: t("File") })[type];

// These are the known inputs and results in crates/workflows/src/data_ports.rs.
function tool(step: Step) {
  const area = { browser: "browser.", computer: "computer.", media: "content." };
  const prefix = area[step.kind as keyof typeof area];
  const name = (step.config as Config | undefined)?.tool;
  if (typeof name !== "string") return;
  if (step.kind === "tool" || (prefix && name.trim().startsWith(prefix))) return name.trim();
}

function setting(step: Step, name: string) {
  return ((step.config as Config | undefined)?.input as Config | undefined)?.[name];
}

function rendersText(value: unknown) {
  if (typeof value !== "string") return false;
  const text = value.trim();
  const inside = text.slice(2, -2);
  return !(text.startsWith("{{") && text.endsWith("}}") && !inside.includes("{{") && !inside.includes("}}"));
}

function fieldTypes(fields?: readonly WorkflowField[]): DataPortType[] {
  const offered: DataPortType[] = [];
  if (fields?.some((f) => f && (f.kind == null || ["text", "long_text", "choice"].includes(f.kind))))
    offered.push("text");
  if (fields?.some((f) => f?.kind === "file")) offered.push("file");
  return offered;
}

// Called only for paths that are available on the step.
export function outputTypes(
  step: Step,
  port: string,
  inputs?: readonly WorkflowField[],
): readonly DataPortType[] {
  const config = (step.config ?? {}) as Config;
  if (step.kind === "switch" && port !== "error") return rendersText(config.value) ? ["text"] : [];
  if (step.kind === "each" && port === "item") {
    const items = config.items;
    return config.until == null && Array.isArray(items) && items.length > 0 && items.every(rendersText)
      ? ["text"]
      : [];
  }
  if (step.kind === "human" && port !== "error" && port !== "timeout") {
    if (typeof config.question !== "string") return [];
    return Array.isArray(config.fields) && fieldTypes(config.fields).includes("file")
      ? ["text", "file"]
      : ["text"];
  }
  if (port !== "out") return [];
  switch (step.kind) {
    case "trigger":
      if (config.on === "manual") return fieldTypes(inputs);
      return config.on === "message" ? ["text"] : [];
    case "agent":
    case "model":
      return ["text"];
    case "transform":
      return rendersText(config.value) ? ["text"] : [];
  }
  switch (tool(step)) {
    case "content.image_edit": {
      const format = setting(step, "export");
      return format === "png" || format === "jpeg" || format === "webp" ? ["image"] : [];
    }
    case "files.get":
    case "files.write":
      return ["file"];
    case "files.read":
      return setting(step, "encoding") === "text" ? ["text", "file"] : ["file"];
    case "documents.text":
      return ["text"];
    default:
      return [];
  }
}

export function inputTypes(step: Step): readonly DataPortType[] {
  switch (step.kind) {
    case "agent":
    case "model":
    case "condition":
    case "switch":
    case "human":
      return ["text"];
    case "code":
    case "end":
    case "transform":
    case "workflow":
      return types;
  }
  switch (tool(step)) {
    case "content.generate": {
      const kind = setting(step, "kind");
      return kind === "image" || kind === "video" ? ["text", "image"] : ["text"];
    }
    case "content.image_edit":
      return ["image"];
    case "files.get":
    case "files.read":
    case "documents.text":
      return ["file"];
    case "files.write":
      return ["text"];
    default:
      return [];
  }
}
