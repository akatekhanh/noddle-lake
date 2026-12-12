import type { Metadata } from "next";
import { Suspense } from "react";
import { InsightsPage } from "@/features/insights/insights-page";

export const metadata: Metadata = { title: "Query insights" };

export default function Page() {
  return (
    <Suspense>
      <InsightsPage />
    </Suspense>
  );
}
