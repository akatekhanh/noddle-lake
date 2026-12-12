import type { Metadata } from "next";
import { Suspense } from "react";
import { MetastoreDetail } from "@/features/account/catalog/metastore-detail";

export const metadata: Metadata = { title: "Metastore" };

type Props = { params: Promise<{ id: string }> };

export default async function Page({ params }: Props) {
  const { id } = await params;
  return (
    <Suspense>
      <MetastoreDetail id={decodeURIComponent(id)} />
    </Suspense>
  );
}
