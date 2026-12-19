import type { Metadata } from "next";
import { Suspense } from "react";
import { EvaluationPage } from "@/features/ai/evaluation/evaluation-page";

export const metadata: Metadata = { title: "Evaluation" };

export default function Page() {
  return (
    <Suspense>
      <EvaluationPage />
    </Suspense>
  );
}
