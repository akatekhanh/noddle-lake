import { FunctionDetail } from "@/features/catalog/objects/function-detail";
import { ModelDetail } from "@/features/catalog/objects/model-detail";
import { VolumeDetail } from "@/features/catalog/objects/volume-detail";
import { decodeSegment, objectKind } from "@/features/catalog/paths";
import { TableDetail } from "@/features/catalog/table/table-detail";

type Props = {
  params: Promise<{ catalog: string; schema: string; table: string }>;
  /** ?type=volume|function|model opens that object (each kind has its own namespace); absent: a table. */
  searchParams: Promise<{ type?: string | string[] }>;
};

export default async function Page({ params, searchParams }: Props) {
  const { catalog: rawCatalog, schema: rawSchema, table: rawName } = await params;
  const catalog = decodeSegment(rawCatalog) ?? rawCatalog;
  const schema = decodeSegment(rawSchema) ?? rawSchema;
  const name = decodeSegment(rawName) ?? rawName;
  switch (objectKind((await searchParams).type)) {
    case "volume":
      return <VolumeDetail key={name} catalog={catalog} schema={schema} volume={name} />;
    case "function":
      return <FunctionDetail key={name} catalog={catalog} schema={schema} fn={name} />;
    case "model":
      return <ModelDetail key={name} catalog={catalog} schema={schema} model={name} />;
    default:
      return <TableDetail catalog={catalog} schema={schema} table={name} />;
  }
}
