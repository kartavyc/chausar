/** The local contract for product operations until the engine contracts are refreshed. */
export type ProductBlockSource = {
  conversation_id: string;
  message_id: string;
  updated_at: number;
  part: number;
  line: number;
};

export type ProductSource = {
  block: ProductBlockSource;
  version: string;
  item: number;
};

export type ProductCard = {
  source: ProductSource;
  title: string;
  store: string | null;
  price: string | null;
  detail: string | null;
  variant: string | null;
  in_stock: boolean | null;
  href: string | null;
  photo_hosts: string[];
};

export type CartEntry = { product: ProductCard; quantity: number };

export type ProductOps = {
  "messages.products": { input: { block: ProductBlockSource; text: string }; output: ProductCard[] };
  "messages.product_photo": { input: { source: ProductSource; photo: number }; output: string };
  "conversations.cart": { input: { conversation_id: string }; output: CartEntry[] };
  "conversations.cart_quantity": {
    input: { source: ProductSource; expected_quantity: number; quantity: number };
    output: CartEntry[];
  };
};
