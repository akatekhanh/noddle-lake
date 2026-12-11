import { contract } from "@/generated/contract";

// ACL ladders of workspace objects (business-spec workspace_objects): a level
// includes every level before it; IS_OWNER is held by the owner and is never
// granted.
export type WorkspaceObjectType = (typeof contract.workspaceObjects)[number]["type"];

export const OWNER_LEVEL = "IS_OWNER";

export function aclLevels(type: WorkspaceObjectType): readonly string[] {
  return contract.workspaceObjects.find((o) => o.type === type)?.levels ?? [];
}

/** Levels a grant may add (everything but IS_OWNER). */
export function grantableLevels(type: WorkspaceObjectType): string[] {
  return aclLevels(type).filter((level) => level !== OWNER_LEVEL);
}

/** Whether holding any of `held` includes `wanted` on the ladder. */
export function holdsLevel(type: WorkspaceObjectType, held: readonly string[], wanted: string): boolean {
  const ladder = aclLevels(type);
  const need = ladder.indexOf(wanted);
  if (need < 0) return false;
  return held.some((level) => ladder.indexOf(level) >= need);
}

/** One-line explanation of a level for hints and tooltips. */
export function describeLevel(type: WorkspaceObjectType, level: string): string {
  const ladder = aclLevels(type);
  const below = ladder.slice(0, ladder.indexOf(level));
  return below.length > 0 ? `${level} includes ${below.join(", ")}.` : `${level} is the first level.`;
}
