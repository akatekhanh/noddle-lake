import type { Metadata } from "next";
import { CatalogsOverview } from "@/features/catalog/overview/catalogs-overview";

export const metadata: Metadata = { title: "Catalog" };

export default function Page() {
  return <CatalogsOverview />;
}
