import { KeyValueList as KitKeyValueList, type KeyValue as KitKeyValue } from "@/components/kit";

export type KeyValue = Omit<KitKeyValue, "copy"> & {
  /** Adds a copy button for this raw text (null/undefined: none). */
  copy?: string | null;
  /** Leave the row out when false. */
  show?: boolean;
};

function toKit(items: KeyValue[]): KitKeyValue[] {
  return items.map(({ show, copy, ...item }) => ({ ...item, copy: copy ?? undefined, hidden: item.hidden || show === false }));
}

/** Key-value facts (kit KeyValueList) with `show` and nullable `copy` shorthands. */
export function KeyValueList({ items, className, layout, columns }: { items: KeyValue[]; className?: string; layout?: "side" | "stacked"; columns?: 1 | 2 | 3 }) {
  return <KitKeyValueList items={toKit(items)} className={className} layout={layout} columns={columns} />;
}
