import type { Metadata } from "next";
import { Suspense } from "react";
import { VectorSearchPage } from "@/features/ai/vector-search/vector-search-page";

export const metadata: Metadata = { title: "Vector search" };

export default function Page() {
  return (
    <Suspense>
      <VectorSearchPage />
    </Suspense>
  );
}
