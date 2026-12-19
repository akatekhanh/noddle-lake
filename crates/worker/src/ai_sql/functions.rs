//! The AI functions as DuckDB (Arrow) scalar functions. Each invocation is
//! one vector of rows: NULL inputs give NULL without a call, the rows are
//! counted against the statement's guard, then sent as one batch
//! (`runtime`). A failed call fails the statement with `CODE: function:
//! detail`, except in `ai_query_with_errors` (fail_on_error false), which
//! returns STRUCT(response, error_message) per row.

use super::columns::{
    BoxError, double_out, ints, result_out, result_type, string_lists, strings, text_list, text_out,
};
use super::error::{AiError, Code};
use super::options::QueryOptions;
use super::runtime::AiRuntime;
use super::spec::{self, DEFAULT_SUMMARY_WORDS, Task, TaskArg};
use duckdb::arrow::array::{ArrayRef, RecordBatch};
use duckdb::arrow::datatypes::DataType;
use duckdb::vscalar::{ArrowFunctionSignature, VArrowScalar};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::Arc;

/// The STRUCT-returning ai_query the rewrite picks for fail_on_error false.
pub const ERRORS_VARIANT: &str = "ai_query_with_errors";
const AI_QUERY: &str = "ai_query";

/// The statement's runtime, shared by every registered function.
#[derive(Clone, Default)]
pub struct AiState(pub Option<Arc<AiRuntime>>);

impl AiState {
    fn runtime(&self) -> Result<&AiRuntime, BoxError> {
        self.0
            .as_deref()
            .ok_or_else(|| "AI functions are not set up on this connection".into())
    }
}

/// Register ai_query, its STRUCT variant and the task functions.
pub fn register(conn: &duckdb::Connection, runtime: Arc<AiRuntime>) -> duckdb::Result<()> {
    let state = AiState(Some(runtime));
    conn.register_scalar_function_with_state::<AiQuery>(AI_QUERY, &state)?;
    conn.register_scalar_function_with_state::<AiQueryWithErrors>(ERRORS_VARIANT, &state)?;
    conn.register_scalar_function_with_state::<TaskFn<0>>(Task::ALL[0].function(), &state)?;
    conn.register_scalar_function_with_state::<TaskFn<1>>(Task::ALL[1].function(), &state)?;
    conn.register_scalar_function_with_state::<TaskFn<2>>(Task::ALL[2].function(), &state)?;
    conn.register_scalar_function_with_state::<TaskFn<3>>(Task::ALL[3].function(), &state)?;
    conn.register_scalar_function_with_state::<TaskFn<4>>(Task::ALL[4].function(), &state)?;
    conn.register_scalar_function_with_state::<TaskFn<5>>(Task::ALL[5].function(), &state)?;
    conn.register_scalar_function_with_state::<TaskFn<6>>(Task::ALL[6].function(), &state)?;
    conn.register_scalar_function_with_state::<TaskFn<7>>(Task::ALL[7].function(), &state)?;
    conn.register_scalar_function_with_state::<TaskFn<8>>(Task::ALL[8].function(), &state)?;
    Ok(())
}

fn sig(params: Vec<DataType>, ret: DataType) -> ArrowFunctionSignature {
    ArrowFunctionSignature::exact(params, ret)
}

/// One row's ai_query request, or None (a NULL input).
type Request = Option<(String, Value)>;

/// The requests of an ai_query batch and the guard they ask for.
fn query_requests(
    input: &RecordBatch,
    with_errors: bool,
) -> Result<(Vec<Request>, Option<u64>), BoxError> {
    let endpoints = strings(input.column(0))?;
    let prompts = strings(input.column(1))?;
    let options = match input.num_columns() {
        3 => strings(input.column(2))?,
        _ => vec![None; input.num_rows()],
    };
    let mut parsed: HashMap<Option<String>, QueryOptions> = HashMap::new();
    let mut lower: Option<u64> = None;
    let mut out = Vec::with_capacity(input.num_rows());
    for ((endpoint, prompt), raw) in endpoints.into_iter().zip(prompts).zip(options) {
        let opts = match parsed.get(&raw) {
            Some(o) => o.clone(),
            None => {
                let o = QueryOptions::parse(raw.as_deref())?;
                if !o.fail_on_error && !with_errors {
                    return Err(Box::new(AiError::invalid(
                        AI_QUERY,
                        "fail_on_error false needs the options as a constant string",
                    )));
                }
                parsed.insert(raw, o.clone());
                o
            }
        };
        if let Some(m) = opts.max_rows {
            lower = Some(lower.map_or(m, |l| l.min(m)));
        }
        out.push(match (endpoint, prompt) {
            (Some(e), Some(p)) if !e.trim().is_empty() => {
                let mut body = json!({ "messages": [{ "role": "user", "content": p }] });
                opts.apply_to(&mut body);
                Some((e, body))
            }
            (Some(_), Some(_)) => {
                return Err(Box::new(AiError::invalid(AI_QUERY, "endpoint is empty")));
            }
            _ => None,
        });
    }
    Ok((out, lower))
}

fn invoke_query(
    state: &AiState,
    input: &RecordBatch,
    with_errors: bool,
) -> Result<ArrayRef, BoxError> {
    let rt = state.runtime()?;
    let (requests, lower) = query_requests(input, with_errors)?;
    let n = requests.iter().filter(|r| r.is_some()).count() as u64;
    rt.admit(AI_QUERY, n, lower)?;
    let answers = rt.chat_many(AI_QUERY, &requests);
    if with_errors {
        let mut failed = 0;
        let rows = answers
            .into_iter()
            .map(|a| match a {
                None => (None, None),
                Some(Ok(text)) => (Some(text), None),
                Some(Err(e)) => {
                    failed += 1;
                    (None, Some(e.to_string()))
                }
            })
            .collect();
        rt.failed(failed);
        return Ok(result_out(rows));
    }
    let mut out = Vec::with_capacity(answers.len());
    for a in answers {
        out.push(a.transpose()?);
    }
    Ok(text_out(out))
}

/// `ai_query(endpoint, prompt [, options])` -> VARCHAR.
pub struct AiQuery;

impl VArrowScalar for AiQuery {
    type State = AiState;

    fn invoke(state: &AiState, input: RecordBatch) -> Result<ArrayRef, BoxError> {
        invoke_query(state, &input, false)
    }

    fn signatures() -> Vec<ArrowFunctionSignature> {
        vec![
            sig(vec![DataType::Utf8, DataType::Utf8], DataType::Utf8),
            sig(
                vec![DataType::Utf8, DataType::Utf8, DataType::Utf8],
                DataType::Utf8,
            ),
        ]
    }
}

/// `ai_query_with_errors(endpoint, prompt [, options])` -> STRUCT(response, error_message).
pub struct AiQueryWithErrors;

impl VArrowScalar for AiQueryWithErrors {
    type State = AiState;

    fn invoke(state: &AiState, input: RecordBatch) -> Result<ArrayRef, BoxError> {
        invoke_query(state, &input, true)
    }

    fn signatures() -> Vec<ArrowFunctionSignature> {
        vec![
            sig(vec![DataType::Utf8, DataType::Utf8], result_type()),
            sig(
                vec![DataType::Utf8, DataType::Utf8, DataType::Utf8],
                result_type(),
            ),
        ]
    }
}

/// Task function `Task::ALL[K]`.
pub struct TaskFn<const K: usize>;

impl<const K: usize> VArrowScalar for TaskFn<K> {
    type State = AiState;

    fn invoke(state: &AiState, input: RecordBatch) -> Result<ArrayRef, BoxError> {
        let task = Task::ALL[K];
        let rt = state.runtime()?;
        if task == Task::Similarity {
            return similarity(rt, &input);
        }
        chat_task(rt, task, &input)
    }

    fn signatures() -> Vec<ArrowFunctionSignature> {
        let text = || DataType::Utf8;
        match Task::ALL[K] {
            Task::Classify | Task::Extract | Task::Mask => vec![
                sig(vec![text(), text_list()], text()),
                sig(vec![text(), text()], text()),
            ],
            Task::Summarize => vec![
                sig(vec![text()], text()),
                sig(vec![text(), DataType::Int64], text()),
            ],
            Task::Translate => vec![sig(vec![text(), text()], text())],
            Task::Similarity => vec![sig(vec![text(), text()], DataType::Float64)],
            Task::Gen | Task::Sentiment | Task::FixGrammar => vec![sig(vec![text()], text())],
        }
    }
}

/// Each row's argument besides the text (None: NULL, no call).
fn task_args(task: Task, input: &RecordBatch) -> Result<Vec<Option<TaskArg>>, BoxError> {
    let n = input.num_rows();
    if input.num_columns() < 2 {
        let arg = match task {
            Task::Summarize => TaskArg::MaxWords(DEFAULT_SUMMARY_WORDS),
            _ => TaskArg::None,
        };
        return Ok(vec![Some(arg); n]);
    }
    let col = input.column(1);
    Ok(match task {
        Task::Classify | Task::Extract | Task::Mask => {
            let mut cache: HashMap<Vec<String>, TaskArg> = HashMap::new();
            let mut out = Vec::with_capacity(n);
            for raw in string_lists(col)? {
                out.push(match raw {
                    None => None,
                    Some(raw) => Some(match cache.get(&raw) {
                        Some(a) => a.clone(),
                        None => {
                            let parsed = spec::labels(&raw, task)
                                .map_err(|m| AiError::invalid(task.function(), m))?;
                            let arg = TaskArg::Labels(parsed);
                            cache.insert(raw, arg.clone());
                            arg
                        }
                    }),
                });
            }
            out
        }
        Task::Summarize => ints(col)?
            .into_iter()
            .map(|w| w.map(TaskArg::MaxWords))
            .collect(),
        Task::Translate => strings(col)?
            .into_iter()
            .map(|l| l.filter(|l| !l.trim().is_empty()).map(TaskArg::Language))
            .collect(),
        _ => vec![Some(TaskArg::None); n],
    })
}

fn chat_task(rt: &AiRuntime, task: Task, input: &RecordBatch) -> Result<ArrayRef, BoxError> {
    let function = task.function();
    let texts = strings(input.column(0))?;
    let args = task_args(task, input)?;
    let live = texts
        .iter()
        .zip(&args)
        .filter(|(t, a)| t.is_some() && a.is_some())
        .count() as u64;
    if live == 0 {
        return Ok(text_out(vec![None; texts.len()]));
    }
    let endpoint = rt.endpoint_for(task)?;
    rt.admit(function, live, None)?;
    let requests: Vec<Request> = texts
        .iter()
        .zip(&args)
        .map(|(t, a)| match (t, a) {
            (Some(t), Some(a)) => Some((endpoint.clone(), spec::chat_body(task, t, a))),
            _ => None,
        })
        .collect();
    let answers = rt.chat_many(function, &requests);
    let mut out = Vec::with_capacity(answers.len());
    for (answer, arg) in answers.into_iter().zip(&args) {
        out.push(match (answer, arg) {
            (Some(a), Some(arg)) => spec::finish(task, &a?, arg).unwrap_or(None),
            _ => None,
        });
    }
    Ok(text_out(out))
}

fn similarity(rt: &AiRuntime, input: &RecordBatch) -> Result<ArrayRef, BoxError> {
    let function = Task::Similarity.function();
    let a = strings(input.column(0))?;
    let b = strings(input.column(1))?;
    let pairs: Vec<Option<(String, String)>> =
        a.into_iter().zip(b).map(|(x, y)| x.zip(y)).collect();
    let live = pairs.iter().filter(|p| p.is_some()).count() as u64;
    if live == 0 {
        return Ok(double_out(vec![None; pairs.len()]));
    }
    let endpoint = rt.endpoint_for(Task::Similarity)?;
    rt.admit(function, live, None)?;
    let texts: Vec<String> = pairs
        .iter()
        .flatten()
        .flat_map(|(x, y)| [x.clone(), y.clone()])
        .collect();
    let vectors = rt.embed_many(function, &endpoint, &texts)?;
    let missing = || {
        AiError::new(
            Code::Unavailable,
            function,
            "an embedding is missing from the answer",
        )
    };
    let mut out = Vec::with_capacity(pairs.len());
    for p in pairs {
        out.push(match p {
            None => None,
            Some((x, y)) => {
                let (vx, vy) = (
                    vectors.get(&x).ok_or_else(missing)?,
                    vectors.get(&y).ok_or_else(missing)?,
                );
                spec::cosine(vx, vy)
            }
        });
    }
    Ok(double_out(out))
}
