import { useHasAll } from "@/engine";
import { useCan } from "@/shell/role";

// Marketplace only opens the matching workspace editor. Check access again at the destination.
const library = ["content.assets", "content.projects", "content.generations"] as const;
const base = [...library, "content.asset_get", "content.project_save", "content.thumbnail"] as const;
const photo = [...base, "content.presets", "content.design_preview", "content.project_get"] as const;
const cut = [...base, "content.video_create", "content.asset_link"] as const;
const studio = [
  ...library,
  "content.design_from_template",
  "content.templates",
  "content.presets",
  "content.brands",
  "content.design_preview",
] as const;
export function useCreativeTools() {
  const can = useCan();
  return {
    photo: useHasAll(photo) && photo.every(can),
    cut: useHasAll(cut) && cut.every(can),
    studio: useHasAll(studio) && studio.every(can),
  };
}
