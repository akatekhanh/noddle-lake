"use client";

import type { ReactNode } from "react";
import { StatTile } from "@/components/kit";

export type FilterTile<V extends string> = {
  /** The filter value the tile applies; null clears the filter ("All"). */
  value: V | null;
  label: string;
  /** undefined while loading; null when unknown. */
  count: number | null | undefined;
  /** Shown instead of the bare count, e.g. "50+" while more pages exist. */
  display?: ReactNode;
  hint?: ReactNode;
  trend?: ReactNode;
  /** Draws the count in the destructive colour when it is above zero (failures). */
  alert?: boolean;
};

type Props<V extends string> = {
  "aria-label": string;
  tiles: FilterTile<V>[];
  value: V | null;
  onChange: (value: V | null) => void;
};

/**
 * A row of KPI tiles (kit StatTile) that double as a filter: clicking one
 * applies its value, clicking the active one again clears it. Keep the
 * value in the URL.
 */
export function FilterTiles<V extends string>({ tiles, value, onChange, ...aria }: Props<V>) {
  return (
    <div role="group" aria-label={aria["aria-label"]} className="mb-3 grid grid-cols-2 gap-2 sm:grid-cols-3 lg:grid-cols-[repeat(auto-fit,minmax(9rem,1fr))]">
      {tiles.map((tile) => {
        const active = tile.value === value;
        return (
          <StatTile
            key={tile.label}
            label={tile.label}
            value={tile.display ?? (tile.count === null ? "-" : tile.count)}
            loading={tile.count === undefined}
            hint={tile.hint}
            trend={tile.trend}
            alert={Boolean(tile.alert && (tile.count ?? 0) > 0)}
            active={active}
            onClick={() => onChange(active ? null : tile.value)}
          />
        );
      })}
    </div>
  );
}
