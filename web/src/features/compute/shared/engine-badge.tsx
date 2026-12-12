import { Chip } from "@/components/kit";
import type { EngineName } from "@/lib/api/endpoints/compute";
import { ENGINE_LABEL } from "../model";

/** Engine name with its tier: DuckDB is native, Spark and Trino are add-ons. */
export function EngineBadge({ engine }: { engine: EngineName }) {
  const addOn = engine !== "duckdb";
  return (
    <span className="inline-flex items-center gap-1">
      <Chip tone={addOn ? "outline" : "neutral"}>{ENGINE_LABEL[engine]}</Chip>
      <span className="text-[11px] text-muted">{addOn ? "add-on" : "native"}</span>
    </span>
  );
}
