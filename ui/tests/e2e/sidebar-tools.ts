import type { Page } from "@playwright/test";
import { expect } from "./fixtures";

export async function openSidebarTools(page: Page, language: "en" | "hi" = "en") {
  const nav = page.getByRole("navigation", { name: language === "en" ? "Main" : "मुख्य", exact: true });
  const tools = nav.getByRole("button", { name: language === "en" ? "Tools" : "टूल", exact: true });
  if ((await tools.getAttribute("aria-expanded")) === "false") await tools.press("Enter");
  await expect(tools).toHaveAttribute("aria-expanded", "true");
}
