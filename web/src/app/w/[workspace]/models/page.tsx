import type { Metadata } from "next";
import { Suspense } from "react";
import { ModelsPage } from "@/features/ai/models/models-page";

export const metadata: Metadata = { title: "Models" };

export default function Page() {
  return (
    <Suspense>
      <ModelsPage />
    </Suspense>
  );
}
