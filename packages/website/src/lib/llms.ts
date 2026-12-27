import { getCollection } from "astro:content";
import { sidebar } from "./sidebar.mjs";

type Item = { slug: string } | { items: Item[] };

const slugs = (items: Item[]): string[] =>
  items.flatMap((item) => ("items" in item ? slugs(item.items) : [item.slug]));

/**
 * The English pages `/llms.txt` lists and `/llms-full.txt` carries: the sidebar's
 * in its order, then any it leaves out. The landing page (`splash`) is a layout,
 * not a text, so it is in neither.
 */
export async function llmsPages() {
  const order = slugs(sidebar);
  const position = (id: string) => (order.includes(id) ? order.indexOf(id) : order.length);
  const pages = await getCollection(
    "docs",
    ({ id, data }) =>
      id !== "ko" && !id.startsWith("ko/") && data.template !== "splash" && !data.draft,
  );
  return pages.sort((a, b) => position(a.id) - position(b.id) || a.id.localeCompare(b.id));
}
