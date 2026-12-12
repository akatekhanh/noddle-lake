import type { Metadata } from "next";
import { Suspense } from "react";
import { ComputeDetail } from "@/features/compute/detail/compute-detail";

export const metadata: Metadata = { title: "Compute" };

type Props = { params: Promise<{ id: string }> };

export default async function Page({ params }: Props) {
  const { id } = await params;
  return (
    <Suspense>
      <ComputeDetail id={decodeURIComponent(id)} />
    </Suspense>
  );
}
