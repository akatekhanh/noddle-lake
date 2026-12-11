import { decodeSegment } from "@/features/catalog/paths";
import { TableDetail } from "@/features/catalog/table/table-detail";

type Props = { params: Promise<{ catalog: string; schema: string; table: string }> };

export default async function Page({ params }: Props) {
  const { catalog, schema, table } = await params;
  return (
    <TableDetail
      catalog={decodeSegment(catalog) ?? catalog}
      schema={decodeSegment(schema) ?? schema}
      table={decodeSegment(table) ?? table}
    />
  );
}
