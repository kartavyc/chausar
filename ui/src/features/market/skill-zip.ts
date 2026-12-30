import { t } from "@/i18n";
import { maxPackFiles, plainSkillPath, type SkillImportFile } from "./skill-file";
import { readZip } from "@/kit/read-zip";

const limit = 16_000_000;
const invalid = () =>
  new Error(t("Choose a ZIP of skill folders with regular files and supported compression."));
const tooLarge = () => new Error(t("Choose a skill ZIP up to 16 MB before and after unpacking."));

/** Read the directory first. Only the selected skill and its referenced files are unpacked. */
export async function skillZip(file: Pick<File, "size" | "arrayBuffer">): Promise<SkillImportFile[]> {
  return readZip(file, { limit, maxFiles: maxPackFiles, validPath: plainSkillPath, invalid, tooLarge });
}
