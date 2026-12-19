//! runQaBenchmarks (phase 16, AC-AI16-04): every benchmark question of the
//! space answered as the curator (CAN_EDIT), exactly as askQaSpace would -
//! a trusted query first, else the model grounded in the assets the
//! curator may browse - without keeping a conversation. The generated SQL
//! goes back next to the expected SQL; the console runs both through the
//! query gateway as the curator and scores them, so no row is seen here.

use serde_json::json;
use tokio::task::JoinSet;

use super::generate::{body, generate};
use super::grounding::ground;
use super::{Asker, QaService};
use crate::application::invoke::{Admission, InvokeRequest, Route};
use crate::domain::AiError;
use crate::domain::assistant::grounding::TableMeta;
use crate::domain::qa::prompt::messages;
use crate::domain::qa::trusted::best_match;
use crate::domain::qa::{Parameter, SpaceDefinition};

/// Model calls in flight at once.
const CONCURRENCY: usize = 4;

/// What every model answer of a run shares.
#[derive(Clone)]
struct Run {
    asker: Asker,
    endpoint: String,
    tables: Vec<TableMeta>,
    traceparent: Option<String>,
}

/// Every benchmark, answered already when a trusted query matches.
fn trusted_first(def: &SpaceDefinition) -> Vec<BenchmarkAnswer> {
    def.benchmarks
        .iter()
        .enumerate()
        .map(|(index, b)| {
            let trusted = best_match(&b.question, &def.trusted_queries);
            BenchmarkAnswer {
                index,
                question: b.question.clone(),
                expected_sql: b.expected_sql.clone(),
                generated_sql: trusted.map(|i| def.trusted_queries[i].sql.trim().to_string()),
                trusted: trusted.is_some(),
                parameters: trusted
                    .map(|i| def.trusted_queries[i].parameters.clone())
                    .unwrap_or_default(),
                error_message: None,
            }
        })
        .collect()
}

/// One benchmark's answer (openapi QaBenchmarkAnswer).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BenchmarkAnswer {
    pub index: usize,
    pub question: String,
    pub expected_sql: String,
    pub generated_sql: Option<String>,
    pub trusted: bool,
    /// The trusted query's parameters (empty for a model answer).
    pub parameters: Vec<Parameter>,
    pub error_message: Option<String>,
}

fn message_of(e: &AiError) -> String {
    match e {
        AiError::Unavailable(_) => {
            lake_query_gateway::application::query::UNAVAILABLE_MESSAGE.to_string()
        }
        other => other.to_string(),
    }
}

impl QaService {
    fn admit_request(
        &self,
        a: &Asker,
        endpoint: &str,
        traceparent: Option<&String>,
    ) -> InvokeRequest {
        InvokeRequest {
            token: a.token.clone(),
            endpoint: endpoint.to_string(),
            route: Route::Chat,
            body: json!({ "model": endpoint, "stream": false }),
            traceparent: traceparent.cloned(),
        }
    }

    /// One model answer; its admission is taken here unless given.
    async fn bench_one(
        &self,
        (a, endpoint, tables): (&Asker, &str, &[TableMeta]),
        question: &str,
        admitted: Option<Admission>,
        traceparent: Option<&String>,
    ) -> Result<Option<String>, AiError> {
        let admission = match admitted {
            Some(x) => x,
            None => {
                let req = self.admit_request(a, endpoint, traceparent);
                self.deps.invoke.admit_call(&req).await?
            }
        };
        let prompt = messages(&a.session.definition, tables, &[], question);
        let reading = generate(&self.deps.invoke, admission, body(endpoint, prompt)).await?;
        Ok(reading.sql)
    }

    /// Answer every benchmark, in order.
    pub async fn run_benchmarks(
        &self,
        token: &str,
        space: uuid::Uuid,
        traceparent: Option<String>,
    ) -> Result<Vec<BenchmarkAnswer>, AiError> {
        let a = self.asker(token, space).await?;
        a.session.may_curate()?;
        let def = &a.session.definition;
        let mut out = trusted_first(def);
        let pending: Vec<usize> = out.iter().filter(|r| !r.trusted).map(|r| r.index).collect();
        if pending.is_empty() {
            return Ok(out);
        }
        // The first model call is admitted before anything is read: no
        // CAN_QUERY (or a used-up limit) refuses the whole run.
        let endpoint = self.endpoint(&a).await?;
        let req = self.admit_request(&a, &endpoint, traceparent.as_ref());
        let first = self.deps.invoke.admit_call(&req).await?;
        let (tables, _) = ground(
            self.deps.defaults.as_ref(),
            &self.deps.catalog,
            token,
            &def.assets,
        )
        .await?;
        let run = Run {
            asker: a.clone(),
            endpoint,
            tables,
            traceparent,
        };
        self.answer_pending(&run, &pending, first, &mut out).await;
        Ok(out)
    }

    /// The model's answers to `pending`, a few at a time; `first` is the
    /// first one's admission.
    async fn answer_pending(
        &self,
        run: &Run,
        pending: &[usize],
        first: Admission,
        out: &mut [BenchmarkAnswer],
    ) {
        let mut first = Some(first);
        for chunk in pending.chunks(CONCURRENCY) {
            let mut set = JoinSet::new();
            for &i in chunk {
                let admitted = first.take();
                let (this, run) = (self.clone_for_task(), run.clone());
                let question = out[i].question.clone();
                set.spawn(async move {
                    let found = this
                        .bench_one(
                            (&run.asker, &run.endpoint, &run.tables),
                            &question,
                            admitted,
                            run.traceparent.as_ref(),
                        )
                        .await;
                    (i, found)
                });
            }
            for (i, found) in set.join_all().await {
                match found {
                    Ok(sql) => out[i].generated_sql = sql,
                    Err(e) => out[i].error_message = Some(message_of(&e)),
                }
            }
        }
    }

    fn clone_for_task(&self) -> QaService {
        QaService {
            deps: self.deps.clone(),
        }
    }
}
