import { createContext, type ReactNode } from "react";
import type { Agent } from "@/contracts";

/** A new question can show its recipient alongside the existing AI picker. */
export const DraftModel = createContext<{
  mentions?: Agent[];
  render: (model: {
    summary: string;
    current: string;
    title: string;
    disabled?: boolean;
    review: () => void;
    credit: ReactNode;
  }) => ReactNode;
} | null>(null);
