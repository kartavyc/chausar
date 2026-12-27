/**
 * What the window shows when the start or the shell itself breaks. It uses nothing else of ours
 * (no words file, no kit, no engine), because any of those may be what broke: an empty window tells
 * the owner nothing. Plain words, Try again, and the details to copy for support, in both languages.
 */
import { Component, type ReactNode, useState } from "react";

const WORDS = {
  en: {
    title: "Chausar could not open this window",
    body: "Something in the app itself went wrong, not in your work. Nothing you made is lost.",
    again: "Try again",
    copy: "Copy the details",
    copied: "Copied. Send them to whoever helps you with Chausar.",
    details: "Details",
  },
  hi: {
    title: "Chausar यह विंडो नहीं खोल सका",
    body: "गड़बड़ी ऐप में ही है, आपके काम में नहीं। आपका बनाया कुछ भी खोया नहीं है।",
    again: "फिर कोशिश करें",
    copy: "विवरण कॉपी करें",
    copied: "कॉपी हो गई। इसे उन्हें भेजें जो Chausar में आपकी मदद करते हैं।",
    details: "विवरण",
  },
};

const BUTTON = {
  padding: "6px 12px",
  border: "1px solid currentColor",
  borderRadius: 6,
  background: "transparent",
  color: "inherit",
  font: "inherit",
  cursor: "pointer",
};

/** The language the owner chose, read straight from where it is kept. */
function words() {
  try {
    const p = JSON.parse(localStorage.getItem("chausar.prefs") ?? "{}") as { language?: string };
    return p.language === "hi" ? WORDS.hi : WORDS.en;
  } catch {
    return WORDS.en;
  }
}

/** Everything support needs, as text. Nothing about the owner's work goes in it. */
export function describe(error: unknown, where: string): string {
  const e = error instanceof Error ? error : new Error(String(error));
  return [
    `Where: ${where}`,
    `When: ${new Date().toISOString()}`,
    `Address: ${location.pathname}`,
    `Browser: ${navigator.userAgent}`,
    `Error: ${e.name}: ${e.message}`,
    e.stack ?? "",
  ].join("\n");
}

export function Broken({ error, where }: { error: unknown; where: string }) {
  const w = words();
  const [copied, setCopied] = useState(false);
  const details = describe(error, where);
  return (
    <main
      role="alert"
      lang={w === WORDS.hi ? "hi" : "en"}
      style={{ maxWidth: 480, margin: "0 auto", padding: "15vh 24px 24px", fontFamily: "inherit" }}
    >
      <h1 style={{ fontSize: 18, fontWeight: 600, margin: 0 }}>{w.title}</h1>
      <p style={{ marginTop: 8, opacity: 0.75 }}>{w.body}</p>
      <div style={{ display: "flex", gap: 8, marginTop: 20, flexWrap: "wrap" }}>
        <button type="button" style={BUTTON} onClick={() => location.reload()}>
          {w.again}
        </button>
        <button
          type="button"
          style={BUTTON}
          onClick={() =>
            void navigator.clipboard
              ?.writeText(details)
              .then(() => setCopied(true))
              .catch(() => setCopied(false))
          }
        >
          {w.copy}
        </button>
      </div>
      {copied && (
        <p role="status" style={{ marginTop: 12, opacity: 0.75 }}>
          {w.copied}
        </p>
      )}
      <details style={{ marginTop: 20 }}>
        <summary style={{ cursor: "pointer" }}>{w.details}</summary>
        <pre style={{ marginTop: 8, whiteSpace: "pre-wrap", fontSize: 12, opacity: 0.75 }}>{details}</pre>
      </details>
    </main>
  );
}

/** Catches whatever the whole app throws while drawing. */
export class Catch extends Component<{ children: ReactNode }, { error: unknown }> {
  override state = { error: null as unknown };
  static getDerivedStateFromError(error: unknown) {
    return { error: error ?? new Error("Unknown") };
  }
  override render() {
    return this.state.error ? <Broken error={this.state.error} where="shell" /> : this.props.children;
  }
}
