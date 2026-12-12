import type { Metadata } from "next";
import { Suspense } from "react";
import { MartsPage } from "@/features/marts/marts-page";

export const metadata: Metadata = { title: "Marts" };

export default function Page() {
  return (
    <Suspense>
      <MartsPage />
    </Suspense>
  );
}
