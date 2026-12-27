import { createElement } from "react";
import { cx } from "@/kit";
import type { Step } from "./model";
import { iconOf } from "./words";

/** The small line icon of a step, the same wherever it is drawn. */
export const StepIcon = ({ step, className }: { step: Step; className?: string }) =>
  createElement(iconOf(step), {
    size: 16,
    strokeWidth: 1.75,
    className: cx("shrink-0 text-mute", className),
    "aria-hidden": true,
  });
