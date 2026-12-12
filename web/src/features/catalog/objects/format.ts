import type { FunctionParam, UcFunction } from "@/lib/api/types";

/** `name(a INT, b STRING) RETURNS STRING`. */
export function signature(fn: Pick<UcFunction, "name" | "input_params" | "data_type">): string {
  const params = (fn.input_params ?? []).map((p) => `${p.name ?? "?"} ${p.type_text ?? ""}`.trim()).join(", ");
  return `${fn.name ?? ""}(${params})${fn.data_type ? ` RETURNS ${fn.data_type}` : ""}`;
}

/**
 * Parses "a INT, b STRING" into input params. Returns null when a part does
 * not have both a name and a type.
 */
export function parseParams(text: string): FunctionParam[] | null {
  const trimmed = text.trim();
  if (trimmed === "") return [];
  const params: FunctionParam[] = [];
  for (const part of trimmed.split(",")) {
    const match = /^\s*([A-Za-z_][A-Za-z0-9_]*)\s+(.+?)\s*$/.exec(part);
    if (!match) return null;
    params.push({ name: match[1], type_text: match[2]!.toUpperCase() });
  }
  return params;
}

/** Object names: letters, digits and underscores (UC identifiers, unquoted). */
export const NAME_PATTERN = /^[A-Za-z_][A-Za-z0-9_-]*$/;
