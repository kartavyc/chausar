import { createContext, use, useState, type ReactNode } from "react";
import { useQueryClient } from "@tanstack/react-query";
import { Minus, Plus, ShoppingCart, Trash2 } from "lucide-react";
import { useAction, useOp, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { Button, Dialog, ErrorNote } from "@/kit";
import { useMay } from "@/shell/role";
import type { CartEntry, ProductSource } from "./product-types";

type CartState = {
  entries?: CartEntry[];
  itemCount: number;
  show: boolean;
  open: () => void;
  editable: boolean;
  pending: boolean;
  set: (source: ProductSource, old: number, quantity: number) => void;
};

export const ThreadCart = createContext<CartState | null>(null);

export function productKey(source: ProductSource) {
  const { block, version, item } = source;
  return JSON.stringify([block.message_id, version, block.part, block.line, item]);
}

export function ThreadCartScope({
  conversation,
  canChat,
  showSource,
  children,
}: {
  conversation: string;
  canChat: boolean;
  showSource: (id: string) => void;
  children: ReactNode;
}) {
  const ws = useWorkspace();
  const cache = useQueryClient();
  const [open, setOpen] = useState(false);
  const mayRead = useMay("conversations.cart");
  const mayChange = useMay("conversations.cart_quantity");
  const input = { conversation_id: conversation };
  const cart = useOp("conversations.cart", input, {
    enabled: mayRead,
    topics: ["messages", "devices", "privacy"],
  });
  const key = ["conversations.cart", ws.id, input];
  const change = useAction("conversations.cart_quantity", {
    onSuccess: (entries) => {
      void cache.cancelQueries({ queryKey: key, exact: true }).then(() => cache.setQueryData(key, entries));
    },
  });
  const editable = canChat && mayChange && mayRead && !!cart.data && !cart.error;
  const entries = cart.error ? undefined : cart.data;
  const itemCount = entries?.reduce((n, entry) => n + entry.quantity, 0) ?? 0;
  const state: CartState = {
    entries,
    itemCount,
    show: mayRead && (itemCount > 0 || open || !!cart.error),
    open: () => setOpen(true),
    editable,
    pending: change.isPending,
    set: (source, expected_quantity, quantity) => {
      if (!editable || change.isPending || source.block.conversation_id !== conversation) return;
      change.mutate({ source, expected_quantity, quantity }, { onError: () => void cart.refetch() });
    },
  };
  return (
    <ThreadCart value={state}>
      {children}
      {mayRead && open && (
        <Dialog
          open={open}
          onOpenChange={setOpen}
          title={t("Thread cart")}
          about={t("Items saved by you in this chat.")}
        >
          {cart.error ? (
            <ErrorNote
              error={cart.error}
              action={<Button onClick={() => void cart.refetch()}>{t("Try again")}</Button>}
            />
          ) : !itemCount ? (
            <p className="text-sm text-fg2">{t("Your cart is empty.")}</p>
          ) : (
            <ul className="divide-y divide-line">
              {entries?.map(({ product, quantity }) => (
                <li
                  key={productKey(product.source)}
                  className="flex flex-wrap items-center justify-between gap-2 py-3"
                >
                  <div className="min-w-0">
                    <p className="font-medium wrap-anywhere" dir="auto">
                      {product.title}
                    </p>
                    <p className="text-sm text-fg2" dir="auto">
                      {[product.variant, product.store, product.price].filter(Boolean).join(" · ")}
                    </p>
                    <Button
                      size="sm"
                      kind="ghost"
                      onClick={() => {
                        setOpen(false);
                        showSource(product.source.block.message_id);
                      }}
                    >
                      {t("Show source message")}
                    </Button>
                  </div>
                  <QuantityControls source={product.source} title={product.title} quantity={quantity} />
                </li>
              ))}
            </ul>
          )}
        </Dialog>
      )}
    </ThreadCart>
  );
}

export function ThreadCartButton() {
  const cart = use(ThreadCart);
  if (!cart?.show) return null;
  return (
    <div className="mx-auto flex w-full max-w-[47rem] justify-end px-6 py-1 narrow:px-3">
      <Button size="sm" onClick={cart.open}>
        <ShoppingCart size={16} aria-hidden="true" />
        {cart.itemCount > 0 ? t("Thread cart ({n})", { n: cart.itemCount }) : t("Thread cart")}
      </Button>
    </div>
  );
}

export function QuantityControls({
  source,
  title,
  quantity,
}: {
  source: ProductSource;
  title: string;
  quantity: number;
}) {
  const cart = use(ThreadCart);
  if (!cart?.editable) {
    return quantity > 0 ? (
      <span className="text-sm text-fg2">{t("In cart: {n}", { n: quantity })}</span>
    ) : null;
  }
  if (quantity === 0) {
    return (
      <Button
        size="sm"
        disabled={cart.pending}
        onClick={() => cart.set(source, 0, 1)}
        aria-label={t("Add {name} to cart", { name: title })}
      >
        <Plus size={14} aria-hidden="true" /> {t("Add to cart")}
      </Button>
    );
  }
  return (
    <div
      className="flex items-center gap-1"
      role="group"
      aria-label={t("Cart quantity for {name}", { name: title })}
    >
      <Button
        size="sm"
        disabled={cart.pending || quantity === 1}
        aria-label={t("Decrease quantity")}
        onClick={() => cart.set(source, quantity, quantity - 1)}
      >
        <Minus size={14} aria-hidden="true" />
      </Button>
      <span aria-live="polite" className="px-1 text-sm tabular-nums">
        {quantity}
      </span>
      <Button
        size="sm"
        disabled={cart.pending || quantity >= 99}
        aria-label={t("Increase quantity")}
        onClick={() => cart.set(source, quantity, quantity + 1)}
      >
        <Plus size={14} aria-hidden="true" />
      </Button>
      <Button
        size="sm"
        kind="ghost"
        disabled={cart.pending}
        aria-label={t("Remove {name} from cart", { name: title })}
        onClick={() => cart.set(source, quantity, 0)}
      >
        <Trash2 size={14} aria-hidden="true" />
      </Button>
    </div>
  );
}
