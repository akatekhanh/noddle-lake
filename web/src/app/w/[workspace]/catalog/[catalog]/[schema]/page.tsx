import { decodeSegment } from "@/features/catalog/paths";
import { SchemaDetail } from "@/features/catalog/schema/schema-detail";

type Props = { params: Promise<{ catalog: string; schema: string }> };

export default async function Page({ params }: Props) {
  const { catalog, schema } = await params;
  return <SchemaDetail catalog={decodeSegment(catalog) ?? catalog} schema={decodeSegment(schema) ?? schema} />;
}
