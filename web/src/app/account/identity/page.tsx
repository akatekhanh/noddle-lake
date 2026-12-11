import type { Metadata } from "next";
import { Suspense } from "react";
import { IdentityPage } from "@/features/account/identity/identity-page";

export const metadata: Metadata = { title: "Identity" };

export default function Page() {
  return (
    <Suspense>
      <IdentityPage />
    </Suspense>
  );
}
