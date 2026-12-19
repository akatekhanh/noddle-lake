import { http, unwrap } from "../client";
import type { components, paths } from "../schema";
import type { ModelVersion } from "../types";

// Phase 17 (P17a, business-spec ai.agents and ai.evaluation) - control-plane
// operations: agent versions of registered models, evaluation datasets and
// runs. Only definitions and per-scorer counts pass here (M1); chats, rows,
// labels and scores go to the AI gateway (src/lib/gateway/ai-agents.ts).

type Schemas = components["schemas"];

export type AgentConfig = Schemas["AgentConfig"];
export type AgentTool = Schemas["AgentTool"];
export type AgentToolType = AgentTool["type"];
export type AgentRunStep = Schemas["AgentRunStep"];
export type EvaluationScorer = Schemas["EvaluationScorer"];
export type ScorerType = EvaluationScorer["type"];
export type EvaluationExample = Schemas["EvaluationExample"];
export type EvaluationScore = Schemas["EvaluationScore"];
export type EvaluationResult = Schemas["EvaluationResult"];
export type EvaluationDataset = Schemas["EvaluationDataset"];
export type EvaluationRun = Schemas["EvaluationRun"];
export type EvaluationRunState = EvaluationRun["state"];
export type ScorerCounts = NonNullable<EvaluationRun["results"]>[number];
export type TraceAssessment = Schemas["TraceAssessment"];
export type CreateEvaluationRun = paths["/1.0/lake/ai/evaluation-runs"]["post"]["requestBody"]["content"]["application/json"];
export type CreateEvaluationDataset = paths["/1.0/lake/ai/evaluation-datasets"]["post"]["requestBody"]["content"]["application/json"];

// Agents ------------------------------------------------------------------------

/** Registers the model's next version as an agent (CREATE MODEL VERSION); it is READY at once. */
export async function createAgentVersion(fullName: string, agent: AgentConfig, comment?: string): Promise<ModelVersion> {
  return unwrap(
    await http().POST("/2.1/unity-catalog/models/{full_name}/agent-versions", {
      params: { path: { full_name: fullName } },
      body: comment ? { agent, comment } : { agent },
    }),
  );
}

// Evaluation datasets ---------------------------------------------------------------

/** Datasets of the calling workspace whose table the caller may SELECT. */
export async function listEvaluationDatasets(): Promise<EvaluationDataset[]> {
  return unwrap(await http().GET("/1.0/lake/ai/evaluation-datasets")).datasets ?? [];
}

/** create: a new empty table (CREATE TABLE on its schema); else an existing table with a request column (SELECT). */
export async function createEvaluationDataset(body: CreateEvaluationDataset): Promise<EvaluationDataset> {
  return unwrap(await http().POST("/1.0/lake/ai/evaluation-datasets", { body }));
}

/** Unregisters the dataset (its creator or a WORKSPACE_ADMIN); the table stays. */
export async function deleteEvaluationDataset(id: string): Promise<void> {
  unwrap(await http().DELETE("/1.0/lake/ai/evaluation-datasets/{id}", { params: { path: { id } } }));
}

// Evaluation runs ---------------------------------------------------------------------

/** Runs whose job the caller may view, newest first; `datasetId` narrows to one dataset. */
export async function listEvaluationRuns(datasetId?: string): Promise<EvaluationRun[]> {
  const query = datasetId ? { dataset_id: datasetId } : {};
  return unwrap(await http().GET("/1.0/lake/ai/evaluation-runs", { params: { query } })).runs ?? [];
}

/** Queues a run as the caller (SELECT, CREATE TABLE, CAN_QUERY on the candidate and judge). */
export async function createEvaluationRun(body: CreateEvaluationRun): Promise<EvaluationRun> {
  return unwrap(await http().POST("/1.0/lake/ai/evaluation-runs", { body }));
}

export async function getEvaluationRun(id: string): Promise<EvaluationRun> {
  return unwrap(await http().GET("/1.0/lake/ai/evaluation-runs/{id}", { params: { path: { id } } }));
}
