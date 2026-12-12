import type { Metadata } from "next";
import { Suspense } from "react";
import { ServingDetail } from "@/features/ai/serving/serving-detail";
import { decodeSegment } from "@/features/catalog/paths";

export const metadata: Metadata = { title: "Serving endpoint" };

type Props = { params: Promise<{ name: string }> };

export default async function Page({ params }: Props) {
  const { name } = await params;
  const decoded = decodeSegment(name) ?? name;
  return (
    <Suspense>
      <ServingDetail key={decoded} name={decoded} />
    </Suspense>
  );
}
