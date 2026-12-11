import type { LucideIcon } from "lucide-react";
import { EmptyState } from "../empty-state";
import { PageHeader } from "../page-header";
import { PageBody } from "./page-body";

/** Stand-in page for an area that is not built yet. */
export function AreaPlaceholder({ label, icon, does }: { label: string; icon: LucideIcon; does?: string }) {
  return (
    <PageBody>
      <PageHeader title={label} icon={icon} />
      <div className="rounded-lg border border-dashed border-parchment">
        <EmptyState kind="no-data" title={`${label} is being built`} description={does} />
      </div>
    </PageBody>
  );
}
