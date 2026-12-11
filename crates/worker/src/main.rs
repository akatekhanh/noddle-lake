//! lake-worker: composition root. Parses config, wires the session builder,
//! retry strategy, result sink and commit hook, then runs the job.

use lake_worker::catalog::AttachSpec;
use lake_worker::config::Config;
use lake_worker::output::{JsonLines, ResultSink};
use lake_worker::retry::BoundedBackoff;
use lake_worker::runner::{Job, run_with_retry};
use lake_worker::session::SessionBuilder;
use lake_worker::session::lockdown::ENABLE_EXTERNAL_ACCESS;
use std::process::ExitCode;

mod barrier;

fn main() -> ExitCode {
    let config = match Config::parse(std::env::args().skip(1), |k| std::env::var(k).ok()) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::from(2);
        }
    };

    let spec = AttachSpec::new(
        &config.endpoint,
        &config.catalog,
        &config.alias,
        &config.token,
    );
    let mut builder = SessionBuilder::new(spec, &config.storage_prefix)
        .extension_dir(
            config
                .extension_dir
                .as_ref()
                .map(|p| p.display().to_string()),
        )
        .temp_dir(Some(config.temp_dir.display().to_string()));
    if config.keep_external_access {
        builder = builder.without_setting(ENABLE_EXTERNAL_ACCESS);
    }
    let job = Job {
        statements: config.statements.clone(),
        transaction: config.transaction,
    };
    let strategy = BoundedBackoff::new(config.retry.max_attempts, config.retry.base_backoff);
    let mut sink = JsonLines::new(std::io::stdout().lock());
    let hook = config.commit_barrier.clone().map(barrier::Barrier::new);
    let hook_fn = hook.as_ref().map(|b| move |attempt: u32| b.wait(attempt));

    let result = run_with_retry(
        || builder.build(),
        &job,
        &strategy,
        &mut sink,
        hook_fn.as_ref().map(|f| f as _),
    );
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

fn kind(e: &lake_worker::runner::JobError) -> &'static str {
    use lake_worker::runner::JobError::*;
    match e {
        CommitConflict(_) => "commit_conflict",
        Failed(_) => "failed",
        Session(_) => "session",
    }
}
