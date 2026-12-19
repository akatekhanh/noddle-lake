import { fetchAllPages, http, unwrap } from "@/lib/api/client";
import type { components } from "@/lib/api/schema";

// Q&A spaces of the calling workspace (business-spec ai.qa_spaces, openapi
// tag qa_spaces). The definition is M1 and comes from the metastore;
// conversations, answers and feedback are M2 and come from the AI gateway
// of the workspace's data plane (gateway.ts). Rows never come from either:
// the browser runs an answer's SQL through the query gateway (run-sql.ts).

type Schemas = components["schemas"];

export type QaSpace = Schemas["QaSpace"];
export type QaSpaceSummary = Schemas["QaSpaceSummary"];
export type QaDefinition = Schemas["QaSpaceDefinition"];
export type QaAsset = Schemas["QaSpaceAsset"];
export type QaAssetType = QaAsset["type"];
export type QaTrustedQuery = Schemas["QaTrustedQuery"];
export type QaTrustedParameter = NonNullable<QaTrustedQuery["parameters"]>[number];
export type QaBenchmark = Schemas["QaBenchmark"];
export type QaChart = Schemas["QaChart"];
export type QaParameter = Schemas["QaParameter"];
export type QaParameterType = QaParameter["type"];
export type QaFeedback = Schemas["QaFeedback"];
export type QaMessage = Schemas["QaMessage"];
export type QaConversation = Schemas["QaConversation"];
export type QaFeedbackRequest = Schemas["QaFeedbackRequest"];
export type QaFeedbackItem = Schemas["QaFeedbackItem"];
export type QaBenchmarkAnswer = Schemas["QaBenchmarkAnswer"];
/** The qa_space ACL ladder (business-spec workspace_objects qa_space). */
export type QaLevel = NonNullable<QaSpace["caller_level"]>;

export function listQaSpaces(): Promise<QaSpaceSummary[]> {
  return fetchAllPages(async (page_token) => {
    const data = unwrap(await http().GET("/1.0/lake/qa-spaces", { params: { query: { page_token } } }));
    return { items: data.spaces, next: data.next_page_token ?? undefined };
  });
}

export async function createQaSpace(body: QaDefinition): Promise<QaSpace> {
  return unwrap(await http().POST("/1.0/lake/qa-spaces", { body }));
}

export async function getQaSpace(id: string): Promise<QaSpace> {
  return unwrap(await http().GET("/1.0/lake/qa-spaces/{id}", { params: { path: { id } } }));
}

export async function updateQaSpace(id: string, body: QaDefinition): Promise<QaSpace> {
  return unwrap(await http().PUT("/1.0/lake/qa-spaces/{id}", { params: { path: { id } }, body }));
}

export async function deleteQaSpace(id: string): Promise<void> {
  unwrap(await http().DELETE("/1.0/lake/qa-spaces/{id}", { params: { path: { id } } }));
}
