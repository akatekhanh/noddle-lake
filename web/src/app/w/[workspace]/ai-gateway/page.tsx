import type { Metadata } from "next";
import { Suspense } from "react";
import { GatewayPage } from "@/features/ai/gateway/gateway-page";

export const metadata: Metadata = { title: "AI gateway" };

export default function Page() {
  return (
    <Suspense>
      <GatewayPage />
    </Suspense>
  );
}
