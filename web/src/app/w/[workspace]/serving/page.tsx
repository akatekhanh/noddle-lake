import type { Metadata } from "next";
import { Suspense } from "react";
import { ServingPage } from "@/features/ai/serving/serving-page";

export const metadata: Metadata = { title: "Model serving" };

export default function Page() {
  return (
    <Suspense>
      <ServingPage />
    </Suspense>
  );
}
