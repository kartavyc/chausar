/** Local speech in a disposable test home. Never open the Mac microphone or download a model. */
import { existsSync, mkdirSync, symlinkSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { engineBinary } from "./engine";
import type { Stage } from "./fixtures";

export const realSpeech = !!process.env.VOICE_LOCAL_MODEL;

export async function installLocalSpeech(app: Stage, workspace: string) {
  // Test the bundled executable when it exists. Only development builds need a link.
  if (!existsSync(join(dirname(engineBinary()), "whisper-cli"))) {
    mkdirSync(join(app.home, "tools/whisper"), { recursive: true });
    symlinkSync(resolve("../tools-local/whisper/whisper-cli"), join(app.home, "tools/whisper/whisper-cli"));
  }
  await app.call(
    "content.tool_add_file",
    {
      name: "model:whisper-base",
      path: resolve(process.env.VOICE_LOCAL_MODEL || "../tools-local/models/ggml-base.bin"),
    },
    workspace,
  );
}
