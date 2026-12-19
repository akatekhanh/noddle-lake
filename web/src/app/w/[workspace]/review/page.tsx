import type { Metadata } from "next";
import { Suspense } from "react";
import { ReviewPage } from "@/features/ai/review/review-page";

export const metadata: Metadata = { title: "Review app" };

export default function Page() {
  return (
    <Suspense>
      <ReviewPage />
    </Suspense>
  );
}
