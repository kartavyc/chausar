/**
 * Text written by a model. Markdown only: HTML is dropped, pictures from the internet are never
 * fetched (an address can carry data out), and links say where they go.
 */
import { Children, type ComponentType, type ReactNode, createContext, memo, use, useMemo } from "react";
import Reader, { type Components, type ExtraProps } from "react-markdown";
import rehypeSanitize, { defaultSchema } from "rehype-sanitize";
import remarkGfm from "remark-gfm";
import { t } from "@/i18n";
import { Link } from "@/shell/router";
import { openPanel } from "@/shell/panel";
import { proseMath } from "./reply-math";
import { Code } from "./code";
import { cx } from "./cx";

const schema = {
  ...defaultSchema,
  protocols: { ...defaultSchema.protocols, href: ["http", "https", "mailto", "tel", "chausar"] },
};

/** Opt-in only for completed agent messages. The reader still parses and sanitises Markdown. */
type Fence = ComponentType<{ language: string; source: string; line?: number }>;
const Position = createContext<{ body: string; lines: string[]; offset: number } | undefined>(undefined);
const FenceContext = createContext<Fence | undefined>(undefined);
export const MarkdownWebLinks = createContext<
  ((href: string, children: ReactNode, standalone: boolean) => ReactNode) | null
>(null);

const StandaloneLink = createContext(false);

function Prose({ node, children }: ExtraProps & { children?: ReactNode }) {
  const pos = use(Position);
  if (!pos || !node) return children;
  const first = node.children[0];
  if (
    node.tagName === "p" &&
    node.children.length === 1 &&
    first?.type === "element" &&
    first.tagName === "a"
  )
    return <StandaloneLink value>{children}</StandaloneLink>;
  // Keep references tied to the reader's original offsets. Rewriting the
  // Markdown before parsing could move a later poster or chart to another line.
  return Children.map(children, (child, i) => {
    const part = node.children[i];
    if (typeof child !== "string" || part?.type !== "text" || !part.position) return child;
    return proseMath(pos.body.slice(part.position.start.offset, part.position.end.offset), child);
  });
}

const parts: Components = {
  p: ({ children, node }) => (
    <p className="my-2.5 first:mt-0 last:mb-0">
      <Prose node={node}>{children}</Prose>
    </p>
  ),
  h1: ({ children }) => <h3 className="mb-1.5 mt-5 text-lg first:mt-0">{children}</h3>,
  h2: ({ children }) => <h3 className="mb-1.5 mt-5 text-lg first:mt-0">{children}</h3>,
  h3: ({ children }) => <h4 className="mb-1 mt-4 first:mt-0">{children}</h4>,
  h4: ({ children }) => <h4 className="mb-1 mt-4 first:mt-0">{children}</h4>,
  ul: ({ children }) => (
    <ul className="my-2.5 list-disc space-y-1 pl-5 marker:text-mute first:mt-0 last:mb-0">{children}</ul>
  ),
  ol: ({ children, start }) => (
    <ol start={start} className="my-2.5 list-decimal space-y-1 pl-5 marker:text-mute first:mt-0 last:mb-0">
      {children}
    </ol>
  ),
  li: ({ children, node }) => (
    <li className="pl-0.5 [&>p]:my-1">
      <Prose node={node}>{children}</Prose>
    </li>
  ),
  blockquote: ({ children }) => (
    <blockquote className="my-3 border-l-2 border-line-strong pl-3 text-fg2">{children}</blockquote>
  ),
  hr: () => <hr className="my-5 border-line" />,
  a: ({ href, children }) => <Anchor href={href}>{children}</Anchor>,
  img: ({ alt }) => <span className="text-mute">[{alt || t("Image")}]</span>,
  table: ({ children }) => (
    <div className="my-3 max-w-full overflow-x-auto" role="region" aria-label={t("Table")} tabIndex={0}>
      <table className="w-full border-collapse text-base wrap-break-word [&_th]:max-w-96 [&_td]:max-w-96">
        {children}
      </table>
    </div>
  ),
  th: ({ children, style, node }) => (
    <th
      scope="col"
      style={style}
      className="border-b border-line-strong py-1.5 pr-4 text-left text-sm font-medium text-fg2 last:pr-0"
    >
      <Prose node={node}>{children}</Prose>
    </th>
  ),
  td: ({ children, style, node }) => (
    <td style={style} className="border-b border-line py-1.5 pr-4 align-top last:pr-0">
      <Prose node={node}>{children}</Prose>
    </td>
  ),
  pre: function CodeFence({ children, node }) {
    const pos = use(Position);
    const from = node?.position?.start.line;
    const to = node?.position?.end.line;
    // Use the Markdown reader's location, never a search by title or text.
    // Only a complete, standalone fence can become a durable reference.
    const opening = from && pos ? /^ {0,3}(```+|~~~+)\s*([\w-]+)\s*$/.exec(pos.lines[from - 1] ?? "") : null;
    const closing = to && pos ? /^ {0,3}(```+|~~~+)\s*$/.exec(pos.lines[to - 1] ?? "")?.[1] : undefined;
    const Preview = use(FenceContext);
    const code = children as { props?: { children?: unknown; className?: string } } | undefined;
    const language = code?.props?.className?.match(/(?:^|\s)language-([\w-]+)(?:\s|$)/)?.[1];
    const source = String(code?.props?.children ?? "").replace(/\n$/, "");
    return Preview && language ? (
      <Preview
        language={language.toLowerCase()}
        source={source}
        line={
          pos && from && opening?.[2] === language && closing?.startsWith(opening[1]!)
            ? pos.offset + from
            : undefined
        }
      />
    ) : (
      <Code className="my-3" value={source} />
    );
  },
  code: ({ children }) => (
    <code className="rounded-sm bg-hover px-1 py-px font-mono text-[0.86em]">{children}</code>
  ),
};

/** `chausar:invoice/obj_1` opens the record beside the conversation. */
function Anchor({ href = "", children }: { href?: string; children?: React.ReactNode }) {
  const renderWebLink = use(MarkdownWebLinks);
  const standalone = use(StandaloneLink);
  const look = "text-link underline decoration-link/35 underline-offset-2 hover:decoration-current";
  const own = /^chausar:([\w-]+)\/([\w-]+)$/.exec(href);
  if (own)
    return (
      <button type="button" className={look} onClick={() => openPanel(own[1] ?? "", own[2] ?? "")}>
        {children}
      </button>
    );
  if (renderWebLink) return renderWebLink(href, children, standalone);
  if (href.startsWith("/") && !href.startsWith("//"))
    return (
      <Link to={href} className={look}>
        {children}
      </Link>
    );
  return (
    <a href={href} target="_blank" rel="noreferrer noopener" title={href} className={look}>
      {children}
    </a>
  );
}

// Even an internal link in a file is just its label. File fences never become interactive replies.
const staticParts: Components = {
  ...parts,
  a: ({ children }) => <>{children}</>,
  img: ({ alt }) => <span className="text-mute">[{alt || t("Image")}]</span>,
};

export const FileMarkdown = memo(function FileMarkdown({ text }: { text: string }) {
  return (
    <div className="wrap-anywhere">
      <FenceContext value={undefined}>
        <Reader
          skipHtml
          remarkPlugins={[remarkGfm]}
          rehypePlugins={[[rehypeSanitize, schema]]}
          components={staticParts}
        >
          {text}
        </Reader>
      </FenceContext>
    </div>
  );
});

const Block = memo(function Block({ text }: { text: string }) {
  return (
    <Reader
      remarkPlugins={[remarkGfm]}
      rehypePlugins={[[rehypeSanitize, schema]]}
      components={parts}
      urlTransform={(url) => url}
    >
      {text}
    </Reader>
  );
});

/**
 * Split at blank lines outside code fences, so while text streams in only the last block is read
 * again. Lists and tables stay whole because their lines are not separated by blanks followed by
 * unindented text of another kind.
 */
export function blocks(text: string): string[] {
  const out: string[] = [];
  let now: string[] = [];
  let fence: string | null = null;
  const listy = (l: string) => /^\s*([-*+]|\d+[.)])\s/.test(l) || /^\s{2,}\S/.test(l);
  for (const line of text.split("\n")) {
    const mark = /^\s*(```+|~~~+)/.exec(line)?.[1];
    if (mark) fence = fence === null ? mark : line.trim().startsWith(fence) ? null : fence;
    const last = now.at(-1);
    const previous = now.findLast((l) => l.trim() !== "");
    if (
      fence === null &&
      !mark &&
      last === "" &&
      line !== "" &&
      !(previous && listy(previous) && listy(line))
    ) {
      out.push(now.join("\n"));
      now = [];
    }
    now.push(line);
  }
  if (now.some((l) => l.trim())) out.push(now.join("\n"));
  return out;
}

export const Markdown = memo(function Markdown({
  text,
  className,
  preview,
}: {
  text: string;
  className?: string;
  preview?: Fence;
}) {
  const list = useMemo(() => {
    let offset = 0;
    return blocks(text).map((body) => {
      const position = preview ? { body, lines: body.split("\n"), offset } : undefined;
      offset += position?.lines.length ?? 0;
      return { body, position };
    });
  }, [text, preview]);
  return (
    <div className={cx("wrap-anywhere [&>*:first-child]:mt-0 [&>*:last-child]:mb-0", className)}>
      <FenceContext value={preview}>
        {list.map((b, i) => (
          // Blocks only ever grow at the end, so position is a stable identity.
          <div key={i} className="my-2.5">
            <Position value={b.position}>
              <Block text={b.body} />
            </Position>
          </div>
        ))}
      </FenceContext>
    </div>
  );
});
