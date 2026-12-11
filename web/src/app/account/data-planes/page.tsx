import type { Metadata } from "next";
import { Suspense } from "react";
import { DataPlanesPage } from "@/features/account/data-planes/data-planes-page";

export const metadata: Metadata = { title: "Data planes" };

export default function Page() {
  return (
    <Suspense>
      <DataPlanesPage />
    </Suspense>
  );
}
