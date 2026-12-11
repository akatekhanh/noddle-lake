import { AreaPlaceholder } from "@/components/kit";
import { workspaceArea, type WorkspaceAreaId } from "./areas";

/** Placeholder page of a workspace-console area that is not built yet. */
export function WorkspaceAreaPlaceholder({ id }: { id: WorkspaceAreaId }) {
  const area = workspaceArea(id);
  return <AreaPlaceholder label={area.label} icon={area.icon} does={area.does} />;
}
