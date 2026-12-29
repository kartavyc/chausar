import { act, type ComponentProps, type ReactNode } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { AddQuote, type QuoteTarget } from "@/features/chat/quote-context";
import { parseReplyForm } from "@/features/chat/reply-blocks";
import ReplyForm from "@/features/chat/reply-form";
import { prefs } from "@/kit/prefs";
import { dispatch, Document, type Element } from "./fake-dom";

vi.mock("@/kit", () => ({
  cx: (...parts: unknown[]) => parts.filter(Boolean).join(" "),
  Button: ({
    children,
    disabled,
    why,
    onClick,
    type = "button",
  }: {
    children: ReactNode;
    disabled?: boolean;
    why?: string | false | null;
    onClick?: (e: { preventDefault: () => void }) => void;
    type?: "button" | "submit" | "reset";
  }) => {
    const stopped = Boolean(why);
    return (
      <button
        type={type}
        disabled={disabled}
        aria-disabled={stopped ? "true" : undefined}
        data-why={why || undefined}
        onClick={stopped ? (e) => e.preventDefault() : onClick}
      >
        {children}
      </button>
    );
  },
  Field: ({ label, error, children }: { label: string; error?: string; children: ReactNode }) => (
    <label>
      <span>{label}</span>
      {children}
      {error && <p role="alert">{error}</p>}
    </label>
  ),
  Input: (props: ComponentProps<"input">) => (
    <input {...props} data-readonly={props.readOnly ? "true" : undefined} />
  ),
  Textarea: (props: ComponentProps<"textarea">) => (
    <textarea {...props} data-readonly={props.readOnly ? "true" : undefined} />
  ),
  Checkbox: ({
    label,
    checked,
    disabled,
    onChange,
  }: {
    label: string;
    checked: boolean;
    disabled?: boolean;
    onChange: (next: boolean) => void;
  }) => (
    <button
      type="button"
      role="checkbox"
      aria-checked={checked ? "true" : "false"}
      disabled={disabled}
      onClick={() => !disabled && onChange(!checked)}
    >
      {label}
    </button>
  ),
  Segmented: ({
    options,
    value,
    onChange,
  }: {
    options: { value: string; label: string; disabled?: boolean }[];
    value: string;
    onChange: (next: string) => void;
  }) => (
    <div role="radiogroup">
      {options.map((o) => (
        <button
          key={o.value}
          type="button"
          role="radio"
          aria-checked={value === o.value ? "true" : "false"}
          disabled={o.disabled}
          onClick={() => !o.disabled && onChange(o.value)}
        >
          {o.label}
        </button>
      ))}
    </div>
  ),
  Choices: ({
    options,
    value,
    onChange,
  }: {
    options: { value: string; label: string; disabled?: boolean }[];
    value: string;
    onChange: (next: string) => void;
  }) => (
    <div role="radiogroup">
      {options.map((o) => (
        <button
          key={o.value}
          type="button"
          role="radio"
          aria-checked={value === o.value ? "true" : "false"}
          disabled={o.disabled}
          onClick={() => !o.disabled && onChange(o.value)}
        >
          {o.label}
        </button>
      ))}
    </div>
  ),
  Select: ({
    value,
    disabled,
    onChange,
    options,
  }: {
    value: string;
    disabled?: boolean;
    onChange: (next: string) => void;
    options: { value: string; label: string }[];
  }) => (
    <select value={value} disabled={disabled} onChange={(e) => onChange(e.target.value)}>
      {options.map((o) => (
        <option key={o.value} value={o.value}>
          {o.label}
        </option>
      ))}
    </select>
  ),
}));

const baseSpec = {
  title: "Workshop brief",
  fields: [
    { id: "topic", label: "Topic", kind: "text", required: true, value: "Portfolio review" },
    {
      id: "format",
      label: "Format",
      kind: "segmented",
      required: true,
      options: ["Online", "In person"],
      value: "Online",
    },
    { id: "notes", label: "Notes", kind: "long_text", placeholder: "Special needs" },
    { id: "remind", label: "Send reminder", kind: "checkbox", value: true },
  ],
};

const updatedSpec = {
  title: "Workshop brief",
  fields: [
    { id: "topic", label: "Topic", kind: "text", required: true, value: "Studio showcase" },
    {
      id: "format",
      label: "Format",
      kind: "segmented",
      required: true,
      options: ["Online", "In person"],
      value: "In person",
    },
    { id: "notes", label: "Notes", kind: "long_text", placeholder: "Special needs" },
    { id: "remind", label: "Send reminder", kind: "checkbox", value: false },
  ],
};

const originalPrefs = prefs.get();
let page: Document;
let root: Root;

beforeEach(() => {
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  page = new Document();
  vi.stubGlobal("document", page);
  vi.stubGlobal("window", Object.assign(new EventTarget(), { HTMLIFrameElement: class {} }));
  vi.stubGlobal("requestAnimationFrame", () => 0);
  page.defaultView = window;
  root = createRoot(page.body as unknown as HTMLElement);
});

afterEach(async () => {
  await act(() => root.unmount());
  prefs.set(originalPrefs);
  vi.unstubAllGlobals();
});

const findButton = (label: string) =>
  page.body.find((e) => e.tagName === "BUTTON" && e.textContent === label).at(-1);

const clickButton = async (label: string) => {
  const button = findButton(label);
  if (!button) throw new Error(`Missing button: ${label}`);
  await act(() => void dispatch(page.body, button, "click"));
};

const reactProps = <T,>(el: Element) =>
  Object.entries(el).find(([key]) => key.startsWith("__reactProps"))?.[1] as T;

const setField = async (tag: "INPUT" | "TEXTAREA", value: string) => {
  const control = page.body.find((e) => e.tagName === tag)[0];
  if (!control) throw new Error(`Missing ${tag}`);
  await act(() => {
    reactProps<{ onChange?: (e: { target: { value: string } }) => void }>(control)?.onChange?.({
      target: { value },
    });
  });
};

const isDisabled = (el: Element | undefined) =>
  Boolean(el && (el.getAttribute("disabled") !== null || el.getAttribute("aria-disabled") === "true"));

describe("ReplyForm interactive drafting, stale review and secret protection", () => {
  it("prepares a reply to the original turn in the draft without auto-sending and respects composer refusal", async () => {
    const source = JSON.stringify(baseSpec);
    const spec = parseReplyForm(source)!;
    const add = vi.fn<(_words: unknown, _target?: QuoteTarget) => boolean>().mockReturnValue(true);

    await act(() =>
      root.render(
        <AddQuote value={add}>
          <ReplyForm spec={spec} source={source} messageId="msg_turn_1" />
        </AddQuote>,
      ),
    );

    await clickButton("In person");
    await clickButton("Reply to this in draft");

    expect(add).toHaveBeenCalledTimes(1);
    expect(add).toHaveBeenCalledWith(
      "Workshop brief\nTopic: Portfolio review\nFormat: In person\nSend reminder: Yes",
      { replyTo: "msg_turn_1" },
    );
    expect(page.body.textContent).toContain("Reply prepared in your draft. Review and send when ready.");

    // Refusal from the composer (for example, checked passages already in draft) never fakes success.
    add.mockReturnValueOnce(false);
    await clickButton("Online");
    expect(page.body.textContent).toContain("Edited since adding to draft.");
    await clickButton("Reply to this in draft");
    expect(page.body.textContent).not.toContain("Reply prepared in your draft. Review and send when ready.");
  });

  it("blocks secret values from previews, quotes and replies, and disables draft actions until cleared", async () => {
    const source = JSON.stringify(baseSpec);
    const spec = parseReplyForm(source)!;
    const add = vi.fn().mockReturnValue(true);

    await act(() =>
      root.render(
        <AddQuote value={add}>
          <ReplyForm spec={spec} source={source} messageId="msg_turn_2" />
        </AddQuote>,
      ),
    );

    const secret = "sk-proj-1234567890abcdef";
    await setField("TEXTAREA", secret);

    expect(page.body.textContent).toContain("Remove private keys, tokens or passwords from Notes.");
    expect(page.body.textContent).toContain("Remove secret values before adding to your draft.");
    expect(page.body.find((e) => e.tagName === "PRE")).toHaveLength(0);
    expect(isDisabled(findButton("Reply to this in draft"))).toBe(true);
    expect(isDisabled(findButton("Quote answers in draft"))).toBe(true);

    await clickButton("Reply to this in draft");
    await act(() => void dispatch(page.body, page.body.find((e) => e.tagName === "FORM")[0]!, "submit"));
    expect(add).not.toHaveBeenCalled();

    // Clearing the secret restores both draft buttons.
    await setField("TEXTAREA", "Need projector");
    expect(isDisabled(findButton("Reply to this in draft"))).toBe(false);
    expect(isDisabled(findButton("Quote answers in draft"))).toBe(false);
    await clickButton("Reply to this in draft");
    expect(add).toHaveBeenCalledWith(expect.stringContaining("Notes: Need projector"), {
      replyTo: "msg_turn_2",
    });
  });

  it("locks stale controls until explicit reload and disables read-only forms in English and Hindi", async () => {
    const source1 = JSON.stringify(baseSpec);
    const spec1 = parseReplyForm(source1)!;
    const source2 = JSON.stringify(updatedSpec);
    const spec2 = parseReplyForm(source2)!;
    const add = vi.fn().mockReturnValue(true);

    const renderForm = (spec: typeof spec1, source: string, quote: typeof add | null = add) =>
      act(() =>
        root.render(
          <AddQuote value={quote}>
            <ReplyForm spec={spec} source={source} messageId="msg_turn_3" />
          </AddQuote>,
        ),
      );

    await renderForm(spec1, source1);
    await clickButton("In person");
    // In-place update arrives while form is dirty.
    await renderForm(spec2, source2);

    expect(page.body.textContent).toContain("This block changed. Review the updated version before quoting.");
    expect(isDisabled(findButton("Reply to this in draft"))).toBe(true);
    expect(isDisabled(findButton("Quote answers in draft"))).toBe(true);
    expect(isDisabled(findButton("Reset answers"))).toBe(true);
    expect(isDisabled(findButton("Online"))).toBe(true);
    expect(isDisabled(findButton("Send reminder"))).toBe(true);
    expect(page.body.find((e) => e.tagName === "INPUT")[0]?.getAttribute("data-readonly")).toBe("true");

    await clickButton("Reply to this in draft");
    expect(add).not.toHaveBeenCalled();

    // Explicit reload clears stale lock and re-enables controls with updated defaults.
    await clickButton("Load updated block");
    expect(isDisabled(findButton("Reply to this in draft"))).toBe(false);
    expect(isDisabled(findButton("Quote answers in draft"))).toBe(false);
    expect(isDisabled(findButton("Online"))).toBe(false);
    await clickButton("Reply to this in draft");
    expect(add).toHaveBeenCalledWith(
      "Workshop brief\nTopic: Studio showcase\nFormat: In person\nSend reminder: No",
      { replyTo: "msg_turn_3" },
    );

    // Read-only chat (no composer) disables form controls and hides draft actions.
    await renderForm(spec2, source2, null);
    expect(page.body.textContent).toContain("This form is read-only until you can write in this chat.");
    expect(isDisabled(page.body.find((e) => e.tagName === "INPUT")[0])).toBe(true);
    expect(isDisabled(page.body.find((e) => e.tagName === "TEXTAREA")[0])).toBe(true);
    expect(isDisabled(findButton("Reset answers"))).toBe(true);
    expect(findButton("Reply to this in draft")).toBeUndefined();

    // Verify Hindi copy for reply, secret guard, stale lock and read-only states.
    prefs.set({ ...originalPrefs, language: "hi" });
    const hiSource1 = JSON.stringify({
      title: "कार्यशाला विवरण",
      fields: [
        { id: "topic", label: "विषय", kind: "text", required: true, value: "डिज़ाइन समीक्षा" },
        { id: "notes", label: "नोट्स", kind: "long_text" },
      ],
    });
    const hiSource2 = JSON.stringify({
      title: "कार्यशाला विवरण",
      fields: [
        { id: "topic", label: "विषय", kind: "text", required: true, value: "नई समीक्षा" },
        { id: "notes", label: "नोट्स", kind: "long_text" },
      ],
    });
    const hiSpec1 = parseReplyForm(hiSource1)!;
    const hiSpec2 = parseReplyForm(hiSource2)!;
    add.mockClear();

    await act(() =>
      root.render(
        <AddQuote value={add}>
          <ReplyForm key="hi" spec={hiSpec1} source={hiSource1} messageId="msg_hi_1" />
        </AddQuote>,
      ),
    );
    await setField("TEXTAREA", "पासवर्ड: 987654");
    expect(page.body.textContent).toContain("नोट्स से निजी कुंजी, टोकन या पासवर्ड हटाएँ।");
    expect(isDisabled(findButton("ड्राफ़्ट में इसका जवाब दें"))).toBe(true);

    await setField("TEXTAREA", "प्रोजेक्टर चाहिए");
    await clickButton("ड्राफ़्ट में इसका जवाब दें");
    expect(add).toHaveBeenCalledWith("कार्यशाला विवरण\nविषय: डिज़ाइन समीक्षा\nनोट्स: प्रोजेक्टर चाहिए", {
      replyTo: "msg_hi_1",
    });
    expect(page.body.textContent).toContain("आपके ड्राफ़्ट में जवाब तैयार है। तैयार होने पर जाँचकर भेजें।");

    await act(() =>
      root.render(
        <AddQuote value={add}>
          <ReplyForm key="hi" spec={hiSpec2} source={hiSource2} messageId="msg_hi_1" />
        </AddQuote>,
      ),
    );
    expect(page.body.textContent).toContain("यह ब्लॉक बदल गया है। ड्राफ़्ट में जोड़ने से पहले नया रूप जाँचें।");
    expect(isDisabled(findButton("ड्राफ़्ट में इसका जवाब दें"))).toBe(true);
    expect(isDisabled(findButton("जवाब फिर से पहले जैसे करें"))).toBe(true);
  });
});
