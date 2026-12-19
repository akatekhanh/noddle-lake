import { quoteIdent } from "@/features/sql/editor/sql-lexer";
import { executeStatement, getStatement, isFinished, type Statement } from "@/lib/api/endpoints/warehouse";
import { samplesFrom } from "./prompt";

// Sample values for a draft (only when the caller ticks them and holds
// SELECT): one small statement on a SQL warehouse the caller can use,
// through the query gateway with the caller's data token, so row filters
// and column masks apply and rows never pass through the control plane.

/** Rows read for samples. */
export const SAMPLE_ROWS = 20;
const POLLS = 15;
const POLL_MS = 1000;

export function sampleStatement(fullName: string): string {
  return `SELECT * FROM ${fullName.split(".").map(quoteIdent).join(".")} LIMIT ${SAMPLE_ROWS}`;
}

export class SampleError extends Error {
  readonly title = "Sample values could not be read";
  constructor(message: string) {
    super(message);
    this.name = "SampleError";
  }
}

const wait = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms));

/** A few distinct values per column of `fullName`, read on `warehouseId`. */
export async function readSamples(workspace: string, warehouseId: string, fullName: string, pollMs = POLL_MS): Promise<Record<string, string[]>> {
  let s: Statement = await executeStatement(workspace, {
    warehouse_id: warehouseId,
    statement: sampleStatement(fullName),
    row_limit: SAMPLE_ROWS,
    wait_seconds: 20,
  });
  for (let i = 0; i < POLLS && !isFinished(s.status); i++) {
    await wait(pollMs);
    s = await getStatement(workspace, s.statement_id);
  }
  if (s.status !== "succeeded") {
    throw new SampleError(s.error?.message ?? (isFinished(s.status) ? `The sample query ended ${s.status}.` : "The sample query is still running; draft without sample values."));
  }
  return samplesFrom(s.columns ?? [], s.rows ?? []);
}
