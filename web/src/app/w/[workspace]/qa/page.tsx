import type { Metadata } from "next";
import { Suspense } from "react";
import { QaSpacesPage } from "@/features/qa-spaces/list/qa-spaces-page";

export const metadata: Metadata = { title: "Q&A spaces" };

export default function Page() {
  return (
    <Suspense>
      <QaSpacesPage />
    </Suspense>
  );
}
