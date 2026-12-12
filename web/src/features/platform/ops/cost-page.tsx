"use client";

import { Coins } from "lucide-react";
import { Card, EmptyState, PageBody, PageHeader } from "@/components/kit";

/** /platform/cost: our cloud cost per account and margin - not built (needs ADR-034 and a cost source). */
export function PlatformCostPage() {
  return (
    <PageBody>
      <PageHeader title="Cost" icon={Coins} description="Our cloud cost per account and plan, revenue and margin. Never shown to accounts." />
      <Card>
        <EmptyState
          kind="no-data"
          title="Not available yet"
          description="Cost needs prices (ADR-034, billing stack) and a cloud cost source. Usage is metered already: see Billing."
        />
      </Card>
    </PageBody>
  );
}
