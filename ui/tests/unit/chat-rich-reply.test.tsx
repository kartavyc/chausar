import { Tooltip } from "radix-ui";
import { renderToStaticMarkup as render } from "react-dom/server";
import { expect, test } from "vitest";
import { Markdown, MarkdownWebLinks } from "@/kit/markdown";
import { replyCode } from "@/kit/reply-code";
import { replyMath } from "@/kit/reply-math";
import { VisualReply } from "@/features/chat/visual-reply";

function answer(text: string) {
  return render(
    <Tooltip.Provider>
      <Markdown text={text} preview={VisualReply} />
    </Tooltip.Provider>,
  );
}

test("a table, equations and code retain their boundaries and original fence lines", () => {
  const text = [
    "Meera owes **₹4,500**. Ratio: $x_1^2$.",
    "",
    "Name | Paid | Share",
    "--- | ---: | ---:",
    "मीरा | ₹7,500 | $\\frac{5}{8}$",
    "",
    "\\[",
    "\\sqrt{9} \\times 2",
    "\\]",
    "",
    "```js",
    "const total = 12000;",
    "```",
    "",
    "Next: \\(a^2\\) and `$b^2$`.",
    "",
    "~~~poster",
    '[{"headline":"Studio day"}]',
    "~~~",
  ].join("\n");
  const html = render(
    <Markdown
      text={text}
      preview={({ line, language }) => (
        <i>
          {language} at {line}
        </i>
      )}
    />,
  );
  expect(html).toContain('role="region" aria-label="Table" tabindex="0"');
  expect(html).toContain('<th scope="col" style="text-align:right"');
  expect(html).toContain("₹7,500");
  expect(html).toContain("<msubsup>");
  expect(html).toContain("<mfrac>");
  expect(html).toContain("<msqrt>");
  expect(html).toContain("<mo>×</mo>");
  expect(html).toContain("<msup>");
  expect(html).toContain("$b^2$");
  expect(html).toContain("js at 11");
  expect(html).toContain("poster at 17");
  expect(
    render(
      <Tooltip.Provider>
        <Markdown text={text} />
      </Tooltip.Provider>,
    ),
  ).not.toContain("<math");
});

test("common math displays without treating prices, labels or inline code as instructions", () => {
  const html = answer(
    "Pay $5 or $10. `$x^2$`\n\n$$\\frac{3}{4} \\times 100\\%$$\n\n```math\n\\text{कुल} = x^2\n```",
  );
  expect(html).toContain("Pay $5 or $10.");
  expect(html).toContain("$x^2$");
  expect(html.match(/<math /g)).toHaveLength(2);
  expect(html).toContain("<mtext>कुल</mtext>");
  expect(html).toContain("<mo>%</mo>");
  expect(html).toContain("Source");
  expect(answer("\\$x^2\\$")).not.toContain("<math");
  expect(answer("Untouched \\(\\unknown{x}\\)")).toContain("\\(\\unknown{x}\\)");
  expect(answer("The gap is $x-y$.")).toContain("<mo>−</mo>");
});

test("unrecognised commands, malformed groups and excessive complexity leave the source readable", () => {
  for (const raw of [
    "\\frac{2}",
    "x^{",
    "x^2^3",
    "a}",
    "\\href{https://example.invalid}{go}",
    "\\htmlId{x}{y}",
    "{".repeat(30) + "x" + "}".repeat(30),
    "x".repeat(200),
    "1".repeat(1025),
  ]) {
    expect(replyMath(raw)).toBeUndefined();
    const html = answer("```latex\n" + raw + "\n```");
    expect(html).toContain(raw);
    expect(html).not.toMatch(/<math|<a |<img/);
  }
  expect(answer("```math\nx^2")).not.toContain("<math");
  expect(answer("```bar\nName,Sales\nA,NaN\n```")).toContain("Here is the original data.");
});

test.each([
  ["ts", "const total = 4500; // ₹\n  return 'मीरा';"],
  ["python", "if paid:\n  return 7500 # matched"],
  ["sql", "select count(*) FROM orders WHERE id = 3 -- sales"],
  ["json", '{"active":false,"due":4500}'],
  ["bash", "export DUE=4500 # draft"],
])("%s colours preserve exact text", (language, source) => {
  const html = render(<pre>{replyCode(source, language)}</pre>);
  expect(html).toMatch(/text-mkt/);
  expect(html).toMatch(/text-sales/);
  expect(
    html
      .replace(/<[^>]*>/g, "")
      .replaceAll("&#x27;", "'")
      .replaceAll("&quot;", '"'),
  ).toBe(source);
});

test("only escaped text is coloured and large or unknown listings remain plain", () => {
  const text = 'const a = "<img src=x onerror=alert(1)>";';
  const html = answer("```js\n" + text + "\n```");
  expect(html).toContain("text-prod");
  expect(html).toContain("&lt;img");
  expect(html).not.toContain("<img");
  expect(replyCode(text, "other")).toBe(text);
  expect(replyCode(text.repeat(1000), "js")).toBe(text.repeat(1000));
  expect(replyCode("0 ".repeat(2000), "js")).toBe("0 ".repeat(2000));
});

test("only lone links in completed answers qualify for a local destination preview", () => {
  const text = "[Workshop](https://studio.example/session)\n\nCheck [details](https://studio.example/info).";
  const html = render(
    <MarkdownWebLinks
      value={(href, label, standalone) => (
        <span data-single={standalone}>
          {label} {href}
        </span>
      )}
    >
      <Markdown text={text} preview={VisualReply} />
    </MarkdownWebLinks>,
  );
  expect(html).toContain('data-single="true">Workshop https://studio.example/session');
  expect(html).toContain('data-single="false">details https://studio.example/info');
});
