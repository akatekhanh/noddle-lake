import { EmptyState, PageBody, PageHeader } from "@/components/kit";
import { plannedArea } from "./products";

/**
 * A workspace area with no backend yet (products.ts PLANNED_AREAS): a real
 * route whose page says what the area will hold and when it arrives. No
 * sample data, no create actions.
 */
export function PlannedAreaPage({ id }: { id: string }) {
  const area = plannedArea(id);
  if (!area) return null;
  return (
    <PageBody>
      <PageHeader title={area.label} icon={area.icon} description={area.holds} />
      <div className="rounded-lg border border-dashed border-border bg-surface">
        <EmptyState kind="no-data" title={`${area.label} arrives with ${area.arrives}`} description="Nothing to show here yet. This page fills in once the area ships; nothing in this workspace changes until then." />
      </div>
    </PageBody>
  );
}
