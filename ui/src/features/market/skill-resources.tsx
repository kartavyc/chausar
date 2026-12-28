import { useEffect, useState } from "react";
import type { SkillFile, SkillVersion } from "@/contracts";
import { t } from "@/i18n";
import { Checkbox, Waiting } from "@/kit";
import { isSkillScript } from "./skill-file";
import { inspectImage, isSkillImage } from "./skill-image";

export function Plain({ text }: { text: string }) {
  return (
    <pre
      tabIndex={0}
      className="max-h-56 overflow-auto whitespace-pre-wrap break-words rounded-md bg-inner p-3 text-sm"
    >
      {text}
    </pre>
  );
}

export function FileContent({ path, text }: SkillFile) {
  return isSkillImage(path) ? <ImagePreview key={path} path={path} text={text} /> : <Plain text={text} />;
}

function ImagePreview({ path, text }: SkillFile) {
  const [result, setResult] = useState<{ text: string; info?: Awaited<ReturnType<typeof inspectImage>> }>();
  useEffect(() => {
    let active = true;
    void inspectImage(path, text).then(
      (info) => active && setResult({ text, info }),
      () => active && setResult({ text }),
    );
    return () => {
      active = false;
    };
  }, [path, text]);
  if (result?.text !== text) return <Waiting />;
  if (!result.info) return <p role="alert">{t("This image could not be verified. Choose another image.")}</p>;
  const { format, width, height, size } = result.info;
  return (
    <figure className="space-y-1">
      <figcaption className="text-sm text-fg2">
        {t("{format} · {size} bytes · {width} × {height} pixels", { format, size, width, height })}
      </figcaption>
      <img
        src={text}
        alt={path}
        loading="lazy"
        className="max-h-56 max-w-full rounded-md bg-inner object-contain"
      />
    </figure>
  );
}

export function ScriptReview(props: {
  checked: boolean;
  onChange: (checked: boolean) => void;
  disabled: boolean;
}) {
  return (
    <div className="mt-2 space-y-2 text-sm">
      <p className="text-fg2">{t("Bundled scripts are available as read-only source text.")}</p>
      <Checkbox
        {...props}
        label={t(
          "I reviewed the new or changed scripts and agree to share their source with this workspace.",
        )}
      />
    </div>
  );
}

export function SupportingFiles({ files }: { files: SkillFile[] }) {
  return files.map((file, i) => (
    <details
      key={i + ":" + file.path}
      open={isSkillImage(file.path) || isSkillScript(file.path)}
      className="border-b border-line py-2"
    >
      <summary className="cursor-pointer break-all text-sm font-medium">{file.path}</summary>
      <FileContent {...file} />
    </details>
  ));
}

/** The files come from this revision, even while a different one is active. */
export function VersionFiles({ version }: { version: SkillVersion }) {
  if (!version.files.length) return null;
  return (
    <section key={version.id} className="mt-3">
      <h4 className="font-medium">{t("Supporting files for version {n}", { n: version.version })}</h4>
      <SupportingFiles files={version.files} />
    </section>
  );
}
