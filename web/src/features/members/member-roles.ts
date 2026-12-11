import type { PermissionsChange, WorkspaceLevel, WorkspaceMember } from "@/lib/api/types";

// Workspace roles (business-spec admin_scopes.workspace): MEMBER <
// WORKSPACE_ADMIN, and an admin is also a member. A member row may carry
// either role or both; the console shows one level per principal.

export const LEVELS: { value: WorkspaceLevel; label: string }[] = [
  { value: "MEMBER", label: "Member" },
  { value: "WORKSPACE_ADMIN", label: "Workspace admin" },
];

export function levelOf(member: WorkspaceMember): WorkspaceLevel {
  return member.roles.includes("WORKSPACE_ADMIN") ? "WORKSPACE_ADMIN" : "MEMBER";
}

export function levelLabel(level: WorkspaceLevel): string {
  return LEVELS.find((l) => l.value === level)?.label ?? level;
}

export function addChange(principal: string, level: WorkspaceLevel): PermissionsChange {
  return { principal, add: [level] };
}

/** Moves a member to `level`, keeping exactly what that level needs. */
export function levelChange(member: WorkspaceMember, level: WorkspaceLevel): PermissionsChange {
  if (level === "WORKSPACE_ADMIN") return { principal: member.principal, add: ["WORKSPACE_ADMIN"] };
  return {
    principal: member.principal,
    add: member.roles.includes("MEMBER") ? [] : ["MEMBER"],
    remove: ["WORKSPACE_ADMIN"],
  };
}

export function removeChange(member: WorkspaceMember): PermissionsChange {
  return { principal: member.principal, remove: [...member.roles] };
}
