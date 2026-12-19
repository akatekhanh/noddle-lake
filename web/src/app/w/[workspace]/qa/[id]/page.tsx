import type { Metadata } from "next";
import { Suspense } from "react";
import { SpacePage } from "@/features/qa-spaces/space/space-page";

export const metadata: Metadata = { title: "Q&A space" };

type Props = { params: Promise<{ id: string }> };

export default async function Page({ params }: Props) {
  const { id } = await params;
  return (
    <Suspense>
      <SpacePage id={decodeURIComponent(id)} />
    </Suspense>
  );
}
