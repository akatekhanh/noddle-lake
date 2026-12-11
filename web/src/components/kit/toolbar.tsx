import { Search } from "lucide-react";
import type { ReactNode } from "react";
import { Input } from "./input";

type Props = {
  /** Optional filter box on the left. Filters replace history (useUrlState). */
  search?: { value: string; onChange: (value: string) => void; placeholder?: string; label?: string };
  /** Actions on the right. */
  children?: ReactNode;
};

export function Toolbar({ search, children }: Props) {
  return (
    <div className="flex flex-wrap items-center justify-between gap-2 pb-3">
      {search ? (
        <div className="relative w-full sm:w-72">
          <Search aria-hidden className="pointer-events-none absolute top-2 left-2.5 size-4 text-ink/60" />
          <Input
            type="search"
            aria-label={search.label ?? search.placeholder ?? "Filter"}
            placeholder={search.placeholder ?? "Filter"}
            value={search.value}
            onChange={(event) => search.onChange(event.target.value)}
            className="pl-8"
          />
        </div>
      ) : (
        <span />
      )}
      {children ? <div className="flex flex-wrap items-center gap-2">{children}</div> : null}
    </div>
  );
}
