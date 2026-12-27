import { use, useEffect, useId, useRef, useState } from "react";
import { ChevronLeft, ChevronRight } from "lucide-react";
import { useAction, useHas, useOp } from "@/engine";
import { t } from "@/i18n";
import { Button, ErrorNote, Waiting } from "@/kit";
import { Code } from "@/kit/code";
import { useMay } from "@/shell/role";
import type { ProductBlockSource, ProductCard } from "./product-types";
import { productKey, QuantityControls, ThreadCart } from "./thread-cart";
import { ChatWebLink } from "./web-link";

export function ProductComparison({ block, text }: { block: ProductBlockSource; text: string }) {
  const supported = useHas("messages.products");
  const cards = useOp("messages.products", { block, text });
  if (!supported) return <Code value={text} className="my-3" />;
  if (cards.error)
    return (
      <>
        <p className="text-sm text-mute">{t("This product comparison is unavailable.")}</p>
        <Code value={text} className="my-3" />
      </>
    );
  if (!cards.data) return <Waiting />;
  return <Carousel items={cards.data} />;
}

function Carousel({ items }: { items: ProductCard[] }) {
  const strip = useRef<HTMLUListElement>(null);
  const heading = useId();
  const [edges, setEdges] = useState({ start: true, end: false });
  useEffect(() => {
    const list = strip.current;
    if (!list) return;
    const measure = () => {
      const start = list.scrollLeft <= 1;
      const end = list.scrollLeft + list.clientWidth >= list.scrollWidth - 1;
      setEdges((old) => (old.start === start && old.end === end ? old : { start, end }));
    };
    const resize = new ResizeObserver(measure);
    resize.observe(list);
    list.addEventListener("scroll", measure, { passive: true });
    measure();
    return () => {
      resize.disconnect();
      list.removeEventListener("scroll", measure);
    };
  }, [items.length]);
  const move = (direction: -1 | 1) => {
    const list = strip.current;
    const first = list?.firstElementChild as HTMLElement | null;
    if (!list || !first) return;
    const distance = first.offsetWidth + parseFloat(getComputedStyle(list).columnGap);
    list.scrollBy({ left: direction * distance });
  };
  return (
    <section
      aria-labelledby={heading}
      className="my-3 min-w-0 rounded-xl border border-line bg-surface p-3 text-base"
    >
      <div className="mb-2 flex flex-wrap items-center justify-between gap-2">
        <h3 id={heading} className="text-sm font-semibold">
          {t("Product comparison")}
        </h3>
        {!(edges.start && edges.end) && (
          <div className="flex gap-1">
            <Button
              size="sm"
              kind="ghost"
              aria-label={t("Previous products")}
              disabled={edges.start}
              onClick={() => move(-1)}
            >
              <ChevronLeft size={16} aria-hidden="true" />
            </Button>
            <Button
              size="sm"
              kind="ghost"
              aria-label={t("Next products")}
              disabled={edges.end}
              onClick={() => move(1)}
            >
              <ChevronRight size={16} aria-hidden="true" />
            </Button>
          </div>
        )}
      </div>
      <ul
        ref={strip}
        tabIndex={0}
        aria-labelledby={heading}
        className="grid snap-x snap-proximity auto-cols-[min(80%,16rem)] grid-flow-col gap-3 overflow-x-auto pb-2"
      >
        {items.map((product) => (
          <Listing key={productKey(product.source)} product={product} />
        ))}
      </ul>
    </section>
  );
}

function Listing({ product }: { product: ProductCard }) {
  const cart = use(ThreadCart);
  const key = productKey(product.source);
  const quantity = cart?.entries?.find((entry) => productKey(entry.product.source) === key)?.quantity ?? 0;
  const title = useId();
  return (
    <li className="min-w-0 snap-start rounded-lg border border-line bg-inner">
      <article aria-labelledby={title} className="flex h-full flex-col gap-2 p-3 wrap-anywhere">
        <h4 id={title} dir="auto" className="font-semibold">
          {product.title}
        </h4>
        {product.photo_hosts.length > 0 && <ProductPhotos product={product} />}
        {(product.price || product.store || product.variant) && (
          <div className="text-sm">
            {product.price && (
              <p dir="auto" className="font-medium">
                {product.price}
              </p>
            )}
            {product.store && (
              <p dir="auto" className="text-fg2">
                {product.store}
              </p>
            )}
            {product.variant && (
              <p dir="auto" className="text-fg2">
                {product.variant}
              </p>
            )}
          </div>
        )}
        {product.in_stock === false && <p className="text-sm text-fg2">{t("Out of stock")}</p>}
        {product.detail && (
          <p dir="auto" className="text-sm text-fg2">
            {product.detail}
          </p>
        )}
        {product.href && <ChatWebLink href={product.href}>{t("View listing")}</ChatWebLink>}
        <div className="mt-auto pt-1">
          {product.in_stock !== false && (
            <QuantityControls source={product.source} title={product.title} quantity={quantity} />
          )}
        </div>
      </article>
    </li>
  );
}

function ProductPhotos({ product }: { product: ProductCard }) {
  const supported = useHas("messages.product_photo");
  const mayLoad = useMay("messages.product_photo");
  const [selected, setSelected] = useState(0);
  const photo = useAction("messages.product_photo", { quiet: true });
  if (!supported || !mayLoad) return null;
  return (
    <div className="space-y-2">
      {photo.data && /^data:image\/(?:png|jpeg|webp);base64,/.test(photo.data) && (
        <img
          src={photo.data}
          alt={product.title}
          className="aspect-[4/3] w-full rounded bg-surface object-contain"
        />
      )}
      {product.photo_hosts.length > 1 && (
        <select
          aria-label={t("Choose product photo")}
          className="w-full rounded-md border border-line bg-surface px-2 py-1 text-sm"
          value={selected}
          disabled={photo.isPending}
          onChange={(event) => {
            photo.reset();
            setSelected(Number(event.target.value));
          }}
        >
          {product.photo_hosts.map((site, n) => (
            <option key={n} value={n}>
              {t("Photo {n} from {site}", { n: n + 1, site })}
            </option>
          ))}
        </select>
      )}
      {photo.error && <ErrorNote error={photo.error} />}
      {photo.data ? (
        <Button kind="ghost" size="sm" onClick={() => photo.reset()}>
          {t("Hide photo")}
        </Button>
      ) : (
        <Button
          size="sm"
          busy={photo.isPending}
          className="h-auto min-h-7 max-w-full py-1 whitespace-normal wrap-anywhere"
          onClick={() => photo.mutate({ source: product.source, photo: selected })}
        >
          {t("Load photo from {site}", { site: product.photo_hosts[selected]! })}
        </Button>
      )}
    </div>
  );
}
