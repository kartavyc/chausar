import { store } from "./store";

// Keep these out of the layout preferences. Resizing a panel in a second
// window must never inadvertently restore message or image previews.
const key = "chausar.display-privacy";
export const previewDefaults = { excerpts: true, pictures: true };
export const previews = store(key, previewDefaults);
export function savedPreviews() {
  try {
    const stored = JSON.parse(localStorage.getItem(key) ?? "{}");
    const p = previews.get();
    return (stored.excerpts ?? true) === p.excerpts && (stored.pictures ?? true) === p.pictures;
  } catch {
    return false;
  }
}
