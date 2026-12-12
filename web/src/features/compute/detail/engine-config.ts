import type { ComputeConnection } from "@/lib/api/endpoints/compute";

// Renders getComputeConnection.properties for pasting: Spark catalog
// settings as spark-defaults.conf lines, a Trino catalog as an iceberg
// connector properties file. The secret stays the API's placeholder.

function sorted(properties: Record<string, string>): [string, string][] {
  return Object.entries(properties).sort(([a], [b]) => a.localeCompare(b));
}

export function sparkDefaults(properties: Record<string, string>): string {
  const entries = sorted(properties);
  const width = Math.max(0, ...entries.map(([key]) => key.length));
  return entries.map(([key, value]) => `${key.padEnd(width)}  ${value}`).join("\n");
}

export function sparkSubmitArgs(properties: Record<string, string>): string {
  return sorted(properties)
    .map(([key, value]) => `  --conf ${key}=${value}`)
    .join(" \\\n");
}

export function trinoProperties(properties: Record<string, string>): string {
  return sorted(properties)
    .map(([key, value]) => `${key}=${value}`)
    .join("\n");
}

/** Blocks to show for one connection, in order. */
export function configBlocks(connection: ComputeConnection): { label: string; caption: string; text: string }[] {
  const props = connection.properties;
  if (connection.engine === "spark") {
    return [
      { label: "Spark configuration", caption: "Add to spark-defaults.conf on the cluster.", text: sparkDefaults(props) },
      { label: "spark-submit flags", caption: "Or pass them per application.", text: `spark-submit \\\n${sparkSubmitArgs(props)}` },
    ];
  }
  const catalog = connection.catalogs[0] ?? "lake";
  return [{ label: "Trino catalog properties", caption: `Save as etc/catalog/${catalog}.properties on every Trino node.`, text: trinoProperties(props) }];
}
