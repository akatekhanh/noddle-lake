import { CatalogDetail } from "@/features/catalog/catalog/catalog-detail";
import { decodeSegment } from "@/features/catalog/paths";

type Props = { params: Promise<{ catalog: string }> };

export default async function Page({ params }: Props) {
  const { catalog } = await params;
  return <CatalogDetail catalog={decodeSegment(catalog) ?? catalog} />;
}
