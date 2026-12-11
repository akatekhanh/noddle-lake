import { AreaPlaceholder } from "@/components/kit";
import { accountArea, type AccountAreaId } from "./areas";

/** Placeholder page of an account-console area that is not built yet. */
export function AccountAreaPlaceholder({ id }: { id: AccountAreaId }) {
  const area = accountArea(id);
  return <AreaPlaceholder label={area.label} icon={area.icon} does={area.does} />;
}
