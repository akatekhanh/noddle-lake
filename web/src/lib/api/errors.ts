import { contract } from "@/generated/contract";
import type { ErrorCode, RefusedSecurable } from "./types";

// Every failed API call becomes an ApiError carrying the business-spec
// error_code (contracts/business-spec.yaml#errors). `behaviour` is that
// entry's fe_behaviour: inline, toast or redirect_to_login.
export type ErrorBehaviour = "inline" | "toast" | "redirect_to_login";

const TITLES: Record<ErrorCode, string> = {
  PERMISSION_DENIED: "Permission denied",
  NOT_FOUND: "Not found",
  ALREADY_EXISTS: "Already exists",
  INVALID_PARAMETER_VALUE: "Invalid value",
  FAILED_PRECONDITION: "Not possible right now",
  TEMPORARILY_UNAVAILABLE: "Temporarily unavailable",
  UNAUTHENTICATED: "Signed out",
  RESOURCE_EXHAUSTED: "Quota reached",
  INTERNAL_ERROR: "Something went wrong on the server",
};

const CODES = new Set<string>(Object.keys(TITLES));

function codeForStatus(status: number): ErrorCode {
  const entry = contract.errors.find((e) => e.http === status);
  return entry && CODES.has(entry.code) ? (entry.code as ErrorCode) : "INTERNAL_ERROR";
}

/** The well-formed entries of an error body's details (anything else is ignored). */
function refusedSecurables(raw: unknown): RefusedSecurable[] {
  if (!Array.isArray(raw)) return [];
  return raw.filter(
    (d): d is RefusedSecurable =>
      typeof d === "object" && d !== null && ["securable_type", "full_name", "privilege"].every((k) => typeof (d as Record<string, unknown>)[k] === "string"),
  );
}

export class ApiError extends Error {
  readonly status: number;
  readonly code: ErrorCode;
  readonly behaviour: ErrorBehaviour;
  /** Server message without the leading "CODE: " prefix. */
  readonly detail: string;
  /** The securables a refusal was about (ErrorResponse.details), when the server named them. */
  readonly details: RefusedSecurable[];

  constructor(status: number, body: unknown) {
    const raw = (body ?? {}) as { error_code?: unknown; message?: unknown; details?: unknown };
    const code =
      typeof raw.error_code === "string" && CODES.has(raw.error_code)
        ? (raw.error_code as ErrorCode)
        : codeForStatus(status);
    const message = typeof raw.message === "string" ? raw.message : "";
    const detail = message.replace(new RegExp(`^${code}:\\s*`), "");
    super(detail || TITLES[code]);
    this.name = "ApiError";
    this.status = status;
    this.code = code;
    this.detail = detail;
    this.details = refusedSecurables(raw.details);
    const entry = contract.errors.find((e) => e.code === code);
    this.behaviour = (entry?.behaviour as ErrorBehaviour | undefined) ?? "toast";
  }

  get title(): string {
    return TITLES[this.code];
  }
}

export function isApiError(error: unknown): error is ApiError {
  return error instanceof ApiError;
}

/** One-line, user-facing description of any error. */
export function describeError(error: unknown): { title: string; detail: string } {
  if (isApiError(error)) {
    // 500 details go to the server log, never to the caller (business-spec errors).
    const detail = error.code === "INTERNAL_ERROR" ? "Try again; the details are in the server log." : error.detail;
    return { title: error.title, detail };
  }
  if (error instanceof Error && !(error instanceof TypeError)) {
    // Errors may carry their own short title (e.g. GatewayUnreachableError).
    const title = "title" in error && typeof error.title === "string" ? error.title : "Request failed";
    return { title, detail: error.message };
  }
  return { title: "Network error", detail: "The console could not reach the server. Check the connection and retry." };
}

/** Copy from business-spec#copy, e.g. message("privileges_updated"). */
export function message(key: keyof typeof contract.copy): string {
  return contract.copy[key];
}
