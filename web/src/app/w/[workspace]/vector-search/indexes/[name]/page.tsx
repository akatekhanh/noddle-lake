import type { Metadata } from "next";
import { Suspense } from "react";
import { IndexDetail } from "@/features/ai/vector-search/index-detail";
import { decodeSegment } from "@/features/catalog/paths";

export const metadata: Metadata = { title: "Vector index" };

type Props = { params: Promise<{ name: string }> };

export default async function Page({ params }: Props) {
  const { name } = await params;
  const decoded = decodeSegment(name) ?? name;
  return (
    <Suspense>
      <IndexDetail key={decoded} name={decoded} />
    </Suspense>
  );
}
