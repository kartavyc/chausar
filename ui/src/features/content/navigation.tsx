import { useHas, useHasAll } from "@/engine";
import { t } from "@/i18n";
import { Segmented, Select } from "@/kit";
import { useCan } from "@/shell/role";
import { useQueryValue } from "@/shell/router";
import { useCreativeTools } from "./creative-tools";

const designOps = [
  "content.design_from_template",
  "content.templates",
  "content.presets",
  "content.brands",
  "content.design_preview",
] as const;

// Use the same checks for the destination, the launchers and their open dialogs.
function useCreationAccess() {
  const can = useCan();
  const { photo, cut } = useCreativeTools();
  return {
    photo,
    cut,
    design: useHasAll(designOps) && designOps.every(can),
    carousel: useHas("content.carousel_create") && can("content.carousel_create"),
    video: useHas("content.video_create") && can("content.video_create"),
    project: useHas("content.project_save") && can("content.project_save"),
    generate: useHas("content.generate") && can("content.generate"),
  };
}

export type CreationAccess = ReturnType<typeof useCreationAccess>;

// Keep the original view values. Existing project breadcrumbs, generation receipts,
// Marketplace shortcuts and the post calendar all share the same /content address.
export function useContentView() {
  const [view, change] = useQueryValue("view");
  const can = useCan();
  const posting = useHas("social.month") && can("social.month");
  const access = useCreationAccess();
  const studio = Object.values(access).some(Boolean);
  const destinations = [
    ...(studio ? [{ value: "studio", label: t("Create") }] : []),
    ...(posting ? [{ value: "posts", label: t("Scheduled posts") }] : []),
    { value: "library", label: t("Library") },
    ...(can("content.brands") ? [{ value: "brand", label: t("Brand") }] : []),
  ];
  const library = [
    { value: "library", label: t("Files") },
    ...(can("content.projects") ? [{ value: "projects", label: t("Projects") }] : []),
    ...(can("content.generations") ? [{ value: "generations", label: t("Generations") }] : []),
  ];
  const shown =
    [...destinations, ...library].find((item) => item.value === view)?.value ??
    (studio ? "studio" : "library");
  return { shown, change, destinations, library, access };
}

export function ContentNavigation({
  shown,
  change,
  destinations,
  library,
}: ReturnType<typeof useContentView>) {
  const browsing = library.some((item) => item.value === shown);
  return (
    <>
      <Segmented
        label={t("Show")}
        value={browsing ? "library" : shown}
        className="[&_button]:px-1.5 sm:[&_button]:px-2.5"
        onChange={(v) => change(v === "studio" ? null : v)}
        options={destinations}
      />
      {browsing && library.length > 1 && (
        <Select
          label={t("Library")}
          className="ml-auto w-40"
          value={shown}
          onChange={(v) => change(v)}
          options={library}
        />
      )}
    </>
  );
}
