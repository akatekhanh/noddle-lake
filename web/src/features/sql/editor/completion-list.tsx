import { Braces, Columns3, Folder, Library, Table2, Type, type LucideIcon } from "lucide-react";
import { cn } from "@/components/kit";
import type { Suggestion, SuggestionKind } from "./suggestions";

const ICONS: Record<SuggestionKind, LucideIcon> = {
  catalog: Library,
  schema: Folder,
  table: Table2,
  column: Columns3,
  keyword: Type,
  function: Braces,
};

type Props = {
  id: string;
  items: Suggestion[];
  active: number;
  loading: boolean;
  /** Pixel position inside the editor box; `above` puts the list's bottom at `top`. */
  position: { left: number; top: number; above: boolean };
  onPick: (item: Suggestion) => void;
  onHover: (index: number) => void;
};

export const optionId = (listId: string, index: number) => `${listId}-option-${index}`;

/** The completion popup under (or above) the caret. Mouse down keeps focus in the editor. */
export function CompletionList({ id, items, active, loading, position, onPick, onHover }: Props) {
  if (items.length === 0 && !loading) return null;
  return (
    <ul
      id={id}
      role="listbox"
      aria-label="Suggestions"
      style={{ left: position.left, ...(position.above ? { bottom: `calc(100% - ${position.top}px)` } : { top: position.top }) }}
      className="absolute z-30 max-h-56 w-72 max-w-[calc(100%-1rem)] overflow-y-auto rounded-md border border-border bg-surface p-1 text-xs shadow-pop"
    >
      {items.map((item, index) => {
        const Icon = ICONS[item.kind];
        return (
          <li
            key={`${item.kind}:${item.label}`}
            id={optionId(id, index)}
            role="option"
            aria-selected={index === active}
            onMouseDown={(event) => {
              event.preventDefault();
              onPick(item);
            }}
            onMouseEnter={() => onHover(index)}
            className={cn("flex h-7 cursor-default items-center gap-2 rounded px-2", index === active ? "bg-accent-soft" : "hover:bg-subtle")}
          >
            <Icon aria-hidden className="size-3.5 shrink-0 text-muted" />
            <span className="truncate font-mono text-ink">{item.label}</span>
            {item.detail ? <span className="ml-auto max-w-[45%] shrink-0 truncate font-mono text-[10px] text-muted">{item.detail}</span> : null}
            <span className="sr-only">{item.kind}</span>
          </li>
        );
      })}
      {loading ? (
        <li role="none" className="px-2 py-1 text-[11px] text-muted">
          Loading names...
        </li>
      ) : null}
    </ul>
  );
}
