import type { ConnectionType } from "@/lib/api/types";

// Options per connection type (openapi CreateConnection). The metastore
// takes only non-secret options; secret ones (password, api key, token) go to
// one workspace's data plane with putConnectionSecrets and are never returned.
export type OptionSpec = { key: string; label: string; secret?: boolean; placeholder?: string; optional?: boolean };

export const CONNECTION_TYPES: { value: ConnectionType; label: string }[] = [
  { value: "POSTGRESQL", label: "PostgreSQL" },
  { value: "MYSQL", label: "MySQL" },
  { value: "HTTP", label: "HTTP service" },
  { value: "OPENAI_COMPATIBLE", label: "OpenAI-compatible model provider" },
  { value: "KAFKA", label: "Kafka / Redpanda" },
];

export const CONNECTION_OPTIONS: Record<ConnectionType, OptionSpec[]> = {
  POSTGRESQL: [
    { key: "host", label: "Host", placeholder: "db.internal" },
    { key: "port", label: "Port", placeholder: "5432" },
    { key: "user", label: "User" },
    { key: "password", label: "Password", secret: true },
  ],
  MYSQL: [
    { key: "host", label: "Host", placeholder: "db.internal" },
    { key: "port", label: "Port", placeholder: "3306" },
    { key: "user", label: "User" },
    { key: "password", label: "Password", secret: true },
  ],
  HTTP: [
    { key: "base_url", label: "Base URL", placeholder: "https://api.example.com" },
    { key: "bearer_token", label: "Bearer token", secret: true, optional: true },
  ],
  OPENAI_COMPATIBLE: [
    { key: "base_url", label: "Base URL", placeholder: "https://provider.example.com/v1" },
    { key: "api_key", label: "API key", secret: true },
  ],
  // ADR-031: Redpanda first-class, any Kafka-protocol broker works.
  KAFKA: [
    { key: "bootstrap_servers", label: "Bootstrap servers", placeholder: "broker-1:9092,broker-2:9092" },
    { key: "flavor", label: "Flavor (redpanda or kafka)", placeholder: "redpanda", optional: true },
    { key: "security_protocol", label: "Security protocol", placeholder: "SASL_SSL", optional: true },
    { key: "sasl_mechanism", label: "SASL mechanism", placeholder: "SCRAM-SHA-256", optional: true },
    { key: "username", label: "Username", optional: true },
    { key: "sasl_password", label: "SASL password", secret: true, optional: true },
    { key: "schema_registry_url", label: "Schema registry URL", placeholder: "http://broker-1:8081", optional: true },
  ],
};

export type SplitOptions = { options: Record<string, string>; secrets: Record<string, string> };

/**
 * The option values to send - non-secret ones for the metastore, secret ones
 * for the data plane - or the label of the first missing required one.
 * `withSecrets: false` skips the secret fields (no data plane to store them in).
 */
export function connectionOptions(type: ConnectionType, values: Record<string, string>, withSecrets = true): SplitOptions | { missing: string } {
  const options: Record<string, string> = {};
  const secrets: Record<string, string> = {};
  for (const spec of CONNECTION_OPTIONS[type]) {
    if (spec.secret && !withSecrets) continue;
    const value = spec.secret ? (values[spec.key] ?? "") : (values[spec.key] ?? "").trim();
    if (value === "") {
      if (!spec.optional) return { missing: spec.label };
      continue;
    }
    (spec.secret ? secrets : options)[spec.key] = value;
  }
  return { options, secrets };
}

/** The secret option values of a type (Set secret), or the first missing required one. */
export function secretOptions(type: ConnectionType, values: Record<string, string>): { secrets: Record<string, string> } | { missing: string } {
  const secrets: Record<string, string> = {};
  for (const spec of CONNECTION_OPTIONS[type].filter((s) => s.secret)) {
    const value = values[spec.key] ?? "";
    if (value === "") {
      if (!spec.optional) return { missing: spec.label };
      continue;
    }
    secrets[spec.key] = value;
  }
  return { secrets };
}

/** Non-secret option specs of a type (the edit form). */
export function plainOptionSpecs(type: ConnectionType): OptionSpec[] {
  return CONNECTION_OPTIONS[type].filter((s) => !s.secret);
}

/** Secret option specs of a type (Set secret). */
export function secretOptionSpecs(type: ConnectionType): OptionSpec[] {
  return CONNECTION_OPTIONS[type].filter((s) => s.secret);
}

/** Secret option names of a type, for the "write-only" note on the detail panel. */
export function secretOptionLabels(type: ConnectionType | undefined): string[] {
  return type ? CONNECTION_OPTIONS[type].filter((s) => s.secret).map((s) => s.label.toLowerCase()) : [];
}
