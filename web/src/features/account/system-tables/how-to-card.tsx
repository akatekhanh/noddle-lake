import { Card, Chip } from "@/components/kit";

type Props = { catalog: string; table: string };

const codeClass = "mt-1.5 overflow-x-auto rounded-md bg-subtle px-3 py-2 font-mono text-xs whitespace-pre text-ink";

/** Grant, then read: the steps to query a system table, with the table's real name. */
export function HowToCard({ catalog, table }: Props) {
  const [, schema = "access", name = "audit"] = table.split(".");
  return (
    <Card title="How to read a system table" description="Nobody can read a system table by default. Grant access like on any other table.">
      <ol className="flex list-decimal flex-col gap-3 pl-5 text-[13px] text-foreground">
        <li>
          <span className="font-medium text-ink">Grant.</span> As a metastore admin, open the {catalog} catalog in a workspace&apos;s catalog
          explorer and grant <Chip>USE CATALOG</Chip> on <code className="font-mono text-xs">{catalog}</code>, <Chip>USE SCHEMA</Chip> on{" "}
          <code className="font-mono text-xs">
            {catalog}.{schema}
          </code>{" "}
          and <Chip>SELECT</Chip> on <code className="font-mono text-xs">{table}</code>. A reader with its own engine also needs{" "}
          <Chip>EXTERNAL USE SCHEMA</Chip>. Grants are audited too.
        </li>
        <li>
          <span className="font-medium text-ink">Query with a SQL job.</span> In a workspace, submit a SQL job on the {catalog} catalog; it is
          attached as <code className="font-mono text-xs">lake</code>.
          <pre aria-label="SQL job example" className={codeClass}>
            {`SELECT action, count(*) AS calls\nFROM lake.${schema}.${name}\nGROUP BY action\nORDER BY calls DESC`}
          </pre>
        </li>
        <li>
          <span className="font-medium text-ink">Or attach it from DuckDB.</span> Point the Iceberg catalog at the metastore with the reader&apos;s
          token, as in Connect DuckDB in the docs.
          <pre aria-label="DuckDB example" className={codeClass}>
            {`ATTACH '${catalog}' AS sys (\n  TYPE ICEBERG,\n  SECRET lake_token,\n  ENDPOINT '<metastore>/api/2.1/unity-catalog/iceberg',\n  ACCESS_DELEGATION_MODE 'vended_credentials'\n);\nSELECT * FROM sys.${schema}.${name} LIMIT 20;`}
          </pre>
        </li>
      </ol>
      <p className="mt-3 text-xs text-muted">
        System tables are read-only: only the platform&apos;s export jobs write them, and they take no row filter or column mask. A row reaches its
        table within two export intervals while a data-plane agent is connected.
      </p>
    </Card>
  );
}
