//! lake-worker: composition root. Parses config, wires the session builder,
//! retry strategy, result sink and commit hook, then runs the job.

use lake_worker::catalog::AttachSpec;
use lake_worker::config::{Config, ConfigError, read_statements};
use lake_worker::output::{JsonLines, ResultSink};
use lake_worker::retry::BoundedBackoff;
use lake_worker::runner::{Job, JobError, run_with_retry};
use lake_worker::session::SessionBuilder;
use lake_worker::session::lockdown::ENABLE_EXTERNAL_ACCESS;
use std::process::ExitCode;

mod barrier;

fn main() -> ExitCode {
    let config = match configure() {
        Ok(c) => c,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::from(2);
        }
    };
    let builder = session_builder(&config);
    let mut sink = JsonLines::new(std::io::stdout().lock());
    let result = run(&config, &builder, &mut sink);
    if config.owns_temp_dir {
        let _ = std::fs::remove_dir_all(&config.temp_dir);
    }
    match result {
        Ok(_) => ExitCode::SUCCESS,
        Err(e) => {
            sink.event(
                "error",
                serde_json::json!({ "kind": kind(&e), "message": e.to_string() }),
            );
            eprintln!("lake-worker: {e}");
            ExitCode::FAILURE
        }
    }
}

/// Config from argv and env, plus the statements on stdin (`--sql-stdin`),
/// read whole before any session exists.
fn configure() -> Result<Config, ConfigError> {
    let mut config = Config::parse(std::env::args().skip(1), |k| std::env::var(k).ok())?;
    if config.sql_stdin {
        let more = read_statements(std::io::stdin().lock())?;
        config.statements.extend(more);
    }
    Ok(config)
}

fn session_builder(config: &Config) -> SessionBuilder {
    let spec = AttachSpec::new(
        &config.endpoint,
        &config.catalog,
        &config.alias,
        &config.token,
    );
    let extension_dir = config
        .extension_dir
        .as_ref()
        .map(|p| p.display().to_string());
    let mut builder = SessionBuilder::new(spec, &config.storage_prefix)
        .extension_dir(extension_dir)
        .temp_dir(Some(config.temp_dir.display().to_string()))
        .limits(config.threads, config.memory_limit.clone());
    let export_dir = config.export.as_ref().and_then(|e| e.path.parent());
    if let Some(dir) = export_dir {
        builder = builder.allow_directory(&dir.display().to_string());
    }
    if config.keep_external_access {
        builder = builder.without_setting(ENABLE_EXTERNAL_ACCESS);
    }
    builder
}

fn run(
    config: &Config,
    builder: &SessionBuilder,
    sink: &mut dyn ResultSink,
) -> Result<u32, JobError> {
    let job = Job {
        statements: config.statements.clone(),
        transaction: config.transaction,
    };
    let strategy = BoundedBackoff::new(config.retry.max_attempts, config.retry.base_backoff);
    let hook = config.commit_barrier.clone().map(barrier::Barrier::new);
    let hook_fn = hook.as_ref().map(|b| move |attempt: u32| b.wait(attempt));
    run_with_retry(
        || builder.build(),
        &job,
        &strategy,
        sink,
        hook_fn.as_ref().map(|f| f as _),
    )
}

fn kind(e: &JobError) -> &'static str {
    match e {
        JobError::CommitConflict(_) => "commit_conflict",
        JobError::Transient(_) => "transient",
        JobError::Failed(_) => "failed",
        JobError::Session(_) => "session",
    }
}
