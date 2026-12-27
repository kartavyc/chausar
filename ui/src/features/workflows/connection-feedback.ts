import { t } from "@/i18n";
import { portOf, waysOut } from "./connections";
import { type WorkflowEdge, dataLabel } from "./data-ports";
import { type Def, find } from "./model";
import { nameOf } from "./words";

export type DataConnectionRefusal = {
  node?: string;
  from?: string;
  to?: string;
  port?: string;
  type?: string;
  reason?: string;
};

export const refusedLine = (def: Def, refusal?: DataConnectionRefusal) =>
  refusal &&
  def.edges.find(
    (e) =>
      e.from === refusal.from &&
      e.to === refusal.to &&
      portOf(e) === refusal.port &&
      (e.type ?? undefined) === refusal.type,
  );

export function connectionFeedback(def: Def, line: WorkflowEdge, reason?: string) {
  const from = find(def, line.from);
  const to = find(def, line.to);
  const path = portOf(line);
  const label = from && waysOut(from).find((p) => p.id === path)?.label;
  const names = { from: from ? nameOf(from) : line.from, to: to ? nameOf(to) : line.to };
  const type = line.type && dataLabel(line.type);
  switch (reason) {
    case "source_data":
      return {
        message: t("{from} does not provide {type} on {path} for {to}.", {
          ...names,
          type: type ?? "",
          path: label || t("Continue"),
        }),
        fix: t("Choose a type this path provides, use Order only, or remove the line."),
      };
    case "target_data":
      return {
        message: t("{to} cannot use {type} from {from}.", { ...names, type: type ?? "" }),
        fix: t("Choose a destination or type that fits, use Order only, or remove the line."),
      };
    case "no_output":
      return {
        message: t("The path {path} from {from} to {to} is missing.", { ...names, path }),
        fix: t("Choose a path that exists or remove the line."),
      };
    case "no_input":
      return {
        message: t("{to} is a Start step and cannot receive a line from {from}.", names),
        fix: t("Choose another destination or remove the line."),
      };
    case "missing_step":
      return {
        message: t("A step on the line from {from} to {to} is missing.", names),
        fix: t("Choose another destination or remove the line."),
      };
    case "crosses_loop":
      return {
        message: t("The line from {from} to {to} crosses a Repeat boundary.", names),
        fix:
          from?.kind === "each" && path === "done"
            ? t("Keep the destination outside the Repeat. Remove the line to it from inside the Repeat.")
            : t(
                "Connect steps within the same Repeat or remove the line. Use After all to continue outside.",
              ),
      };
    case "circle":
      return {
        message: t("The line from {from} to {to} makes a circle.", names),
        fix: t("Remove the line or use a Repeat step."),
      };
    case "duplicate":
      return {
        message: t("There is more than one line from {from} to {to} on this path.", names),
        fix: t("Choose a different line type or remove the connection and add one line."),
      };
  }
}
