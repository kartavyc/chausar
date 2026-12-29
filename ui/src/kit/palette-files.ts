import { validPalette, type Palette } from "./palette";
import { store } from "./store";
type Library = { palettes: Palette[]; skipped: number; limited: boolean };
type Status = Library & { state: "idle" | "available" | "offline" };
type Desktop = { core?: { invoke?: (command: string) => Promise<unknown> } };
const native = () => (window.__TAURI__ as Desktop | undefined)?.core?.invoke;
const empty = { palettes: [], skipped: 0, limited: false };
export const paletteFiles = store<Status>(null, { ...empty, state: "idle" });
let checking = false;

export async function scanPalettes() {
  const invoke = native();
  if (!invoke || checking) return;
  checking = true;
  try {
    const data = (await invoke("device_palettes")) as Library;
    if (
      !Array.isArray(data?.palettes) ||
      data.palettes.length > 32 ||
      !data.palettes.every((p) => validPalette(p) && p.id)
    )
      throw new Error();
    const next: Status = { ...data, state: "available" };
    if (JSON.stringify(next) !== JSON.stringify(paletteFiles.get())) paletteFiles.set(next);
  } catch {
    // Older shells have no palette folder. File import still works.
    if (paletteFiles.get().state !== "offline") paletteFiles.set({ ...empty, state: "offline" });
  } finally {
    checking = false;
  }
}
export async function showPalettes() {
  const invoke = native();
  if (!invoke) throw new Error();
  await invoke("show_palettes");
}
export function watchPalettes(usingFolder: () => boolean, update: () => void) {
  if (!native()) return;
  paletteFiles.subscribe(update);
  const refresh = () => {
    if (document.visibilityState === "visible") void scanPalettes();
  };
  refresh();
  window.addEventListener("focus", refresh);
  document.addEventListener("visibilitychange", refresh);
  window.setInterval(() => {
    // Keep following the selected file if its directory was briefly unavailable.
    if (usingFolder()) refresh();
  }, 5000);
}
