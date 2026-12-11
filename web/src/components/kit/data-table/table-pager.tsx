"use client";

import { ChevronLeft, ChevronRight } from "lucide-react";
import { Button } from "../button";
import { Select } from "../select";
import { PAGE_SIZES } from "./use-table-url-state";

type Props = { page: number; size: number; total: number; onPage: (page: number) => void; onSize: (size: number) => void };

export function TablePager({ page, size, total, onPage, onSize }: Props) {
  const pages = Math.max(1, Math.ceil(total / size));
  const first = total === 0 ? 0 : (page - 1) * size + 1;
  const last = Math.min(total, page * size);
  return (
    <div className="flex flex-wrap items-center justify-between gap-2 text-xs text-muted">
      <span className="tabular-nums">
        {first}-{last} of {total}
      </span>
      <div className="flex items-center gap-2">
        <div className="w-20">
          <Select
            size="sm"
            aria-label="Rows per page"
            value={String(size)}
            onValueChange={(value) => onSize(Number(value))}
            options={PAGE_SIZES.map((n) => ({ value: String(n), label: `${n} rows` }))}
          />
        </div>
        <Button size="sm" iconOnly icon={ChevronLeft} aria-label="Previous page" disabled={page <= 1} onClick={() => onPage(page - 1)} />
        <span className="tabular-nums">
          {page} / {pages}
        </span>
        <Button size="sm" iconOnly icon={ChevronRight} aria-label="Next page" disabled={page >= pages} onClick={() => onPage(page + 1)} />
      </div>
    </div>
  );
}
