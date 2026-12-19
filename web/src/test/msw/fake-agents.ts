// Phase 17 (P17a) fakes: agent versions (createAgentVersion on the fake UC
// models), evaluation datasets and runs on the metastore, and the AI
// gateway's dataset rows and review labels. Tests install them with
// `useFakeAgents()` (server.use, reset by the shared afterEach) and read or
// seed `agents.current`.
import { http, HttpResponse } from "msw";
import type { AgentConfig, EvaluationDataset, EvaluationExample, EvaluationRun, TraceAssessment } from "@/lib/api/endpoints/ai-agents";
import type { CreateAssessment } from "@/lib/gateway/ai-agents";
import { db, FAKE_AI_GATEWAY_URL } from "./fake-db";
import { caller } from "./fake-metastore";
import { server } from "./server";
import { ucObjects } from "./fake-uc-objects";

const UC = "*/api/2.1/unity-catalog";
const LAKE = "*/api/1.0/lake/ai";
const GATEWAY = `${FAKE_AI_GATEWAY_URL}/api/1.0/ai`;
const T0 = Date.UTC(2026, 11, 1);

type Forced = { status: number; code: string; message: string };

export type AgentsState = {
  datasets: EvaluationDataset[];
  runs: EvaluationRun[];
  assessments: Record<string, TraceAssessment[]>;
  appended: { table: string; rows: EvaluationExample[] }[];
  labels: { endpoint: string; body: CreateAssessment }[];
  createdRuns: unknown[];
  /** Forced refusals by operation name (listTraceAssessments, createTraceAssessment, createAgentVersion, ...). */
  force: Record<string, Forced>;
};

export const agents: { current: AgentsState } = { current: emptyAgents() };

function emptyAgents(): AgentsState {
  return { datasets: [], runs: [], assessments: {}, appended: [], labels: [], createdRuns: [], force: {} };
}

function error({ status, code, message }: Forced) {
  return HttpResponse.json({ error_code: code, message: `${code}: ${message}` }, { status });
}

function forced(op: string): Response | null {
  const f = agents.current.force[op];
  return f ? error(f) : null;
}

function tokenOk(request: Request): boolean {
  const token = request.headers.get("authorization")?.replace(/^Bearer /, "") ?? "";
  return db.current.dataTokens.includes(token);
}

export function seedDataset(table: string, extra: Partial<EvaluationDataset> = {}): EvaluationDataset {
  const dataset: EvaluationDataset = { id: crypto.randomUUID(), table, columns: ["request", "expected_response"], created_by: caller.principal, created_at: T0, ...extra };
  agents.current.datasets.push(dataset);
  return dataset;
}

export function seedRun(dataset: EvaluationDataset, extra: Partial<EvaluationRun> = {}): EvaluationRun {
  const id = extra.id ?? crypto.randomUUID();
  const run: EvaluationRun = {
    id,
    dataset_id: dataset.id,
    dataset_table: dataset.table,
    candidate_endpoint: "support",
    scorers: [{ type: "correctness", name: "correctness" }],
    results_table: `${dataset.table}_eval_${id.replace(/-/g, "").slice(0, 8)}`,
    job_id: crypto.randomUUID(),
    state: "succeeded",
    max_rows: 500,
    results: [],
    created_by: caller.principal,
    created_at: T0,
    ...extra,
  };
  agents.current.runs.push(run);
  return run;
}

/** Installs the phase-17 handlers for one test and starts from an empty state. */
export function useFakeAgents() {
  agents.current = emptyAgents();
  server.use(
    http.post(`${UC}/models/:fullName/agent-versions`, async ({ params, request }) => {
      const refused = forced("createAgentVersion");
      if (refused) return refused;
      const body = (await request.json()) as { agent: AgentConfig; comment?: string };
      const full = String(params.fullName);
      const list = (ucObjects.current.versions[full] ??= []);
      const version = { model_name: full, version: list.length + 1, status: "READY" as const, kind: "agent" as const, agent: body.agent, comment: body.comment ?? null, created_at: Date.now(), created_by: caller.principal };
      list.push(version);
      return HttpResponse.json(version);
    }),
    http.get(`${LAKE}/evaluation-datasets`, () => HttpResponse.json({ datasets: agents.current.datasets })),
    http.post(`${LAKE}/evaluation-datasets`, async ({ request }) => {
      const refused = forced("createEvaluationDataset");
      if (refused) return refused;
      const body = (await request.json()) as { table: string; create?: boolean };
      return HttpResponse.json(seedDataset(body.table, { columns: body.create ? ["request", "expected_response", "expected_facts", "guidelines", "source_trace_id"] : ["request"] }), { status: 201 });
    }),
    http.delete(`${LAKE}/evaluation-datasets/:id`, ({ params }) => {
      agents.current.datasets = agents.current.datasets.filter((d) => d.id !== params.id);
      return new HttpResponse(null, { status: 204 });
    }),
    http.get(`${LAKE}/evaluation-runs`, ({ request }) => {
      const dataset = new URL(request.url).searchParams.get("dataset_id");
      const runs = agents.current.runs.filter((r) => !dataset || r.dataset_id === dataset).sort((a, b) => b.created_at - a.created_at);
      return HttpResponse.json({ runs });
    }),
    http.post(`${LAKE}/evaluation-runs`, async ({ request }) => {
      const refused = forced("createEvaluationRun");
      if (refused) return refused;
      const body = (await request.json()) as { dataset_id: string; candidate_endpoint: string; label?: string | null };
      agents.current.createdRuns.push(body);
      const dataset = agents.current.datasets.find((d) => d.id === body.dataset_id)!;
      return HttpResponse.json(seedRun(dataset, { ...(body as Partial<EvaluationRun>), state: "pending", created_at: Date.now() }), { status: 201 });
    }),
    http.get(`${LAKE}/evaluation-runs/:id`, ({ params }) => {
      const run = agents.current.runs.find((r) => r.id === params.id);
      return run ? HttpResponse.json(run) : error({ status: 404, code: "NOT_FOUND", message: "no such run" });
    }),
    http.post(`${GATEWAY}/evaluation-datasets/:table/rows`, async ({ params, request }) => {
      if (!tokenOk(request)) return error({ status: 401, code: "UNAUTHENTICATED", message: "bad data token" });
      const refused = forced("appendEvaluationRows");
      if (refused) return refused;
      const { rows } = (await request.json()) as { rows: EvaluationExample[] };
      agents.current.appended.push({ table: String(params.table), rows });
      return HttpResponse.json({ queued: rows.length }, { status: 202 });
    }),
    http.get(`${GATEWAY}/serving-endpoints/:name/assessments`, ({ params, request }) => {
      if (!tokenOk(request)) return error({ status: 401, code: "UNAUTHENTICATED", message: "bad data token" });
      const refused = forced("listTraceAssessments");
      if (refused) return refused;
      return HttpResponse.json({ assessments: agents.current.assessments[String(params.name)] ?? [] });
    }),
    http.post(`${GATEWAY}/serving-endpoints/:name/assessments`, async ({ params, request }) => {
      if (!tokenOk(request)) return error({ status: 401, code: "UNAUTHENTICATED", message: "bad data token" });
      const refused = forced("createTraceAssessment");
      if (refused) return refused;
      const body = (await request.json()) as CreateAssessment;
      const endpoint = String(params.name);
      agents.current.labels.push({ endpoint, body });
      const assessment: TraceAssessment = { assessment_id: crypto.randomUUID(), trace_id: body.trace_id, rating: body.rating, rationale: body.rationale ?? null, expected_response: body.expected_response ?? null, labeler: caller.principal, at: Date.now() };
      (agents.current.assessments[endpoint] ??= []).unshift(assessment);
      return HttpResponse.json({ assessment_id: assessment.assessment_id, appended_to: body.dataset ?? null }, { status: 202 });
    }),
  );
}
