//! lake-oltp-reconcile: hardens existing instance databases on the OLTP
//! server the way `provision` hardens new ones (ADR-037 default). An
//! operator runs it by hand; no service runs it on startup.
//!
//!   lake-oltp-reconcile [--apply] [--all] [--database NAME]
//!
//!   (none)            report what each db_* database lacks; change nothing
//!   --apply           harden the databases that lack something
//!   --all             with --apply, harden every database (re-runs the
//!                     in-database steps on those that look done)
//!   --database NAME   only this database
//!
//! Connects with the provider's admin login (LAKE_OLTP_URL, or
//! LAKE_OLTP_HOST / _PORT / _USER / _PASSWORD; user lake_oltp_admin by
//! default). Prints database names and SQLSTATEs only, never a setting value.

use std::process::ExitCode;

use lake_oltp::adapters::{DatabaseReport, Outcome, ReconcileOptions, ServerConfig, StaticServer};

const USAGE: &str = "usage: lake-oltp-reconcile [--apply] [--all] [--database NAME]";

fn parse(args: &[String]) -> Result<ReconcileOptions, String> {
    let mut options = ReconcileOptions::default();
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--apply" => options.apply = true,
            "--all" => options.all = true,
            "--database" => {
                let name = it.next().ok_or("--database needs a name")?;
                options.only = Some(name.clone());
            }
            other => return Err(format!("unknown argument {other}")),
        }
    }
    Ok(options)
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "-h" || a == "--help") {
        println!("{USAGE}");
        return ExitCode::SUCCESS;
    }
    let options = match parse(&args) {
        Ok(options) => options,
        Err(e) => {
            eprintln!("{e}\n{USAGE}");
            return ExitCode::from(2);
        }
    };
    let config = match ServerConfig::from_env(&|key| std::env::var(key).ok()) {
        Ok(Some(config)) => config,
        Ok(None) => {
            eprintln!("no OLTP server configured (LAKE_OLTP_URL or LAKE_OLTP_PASSWORD)");
            return ExitCode::from(2);
        }
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::from(2);
        }
    };
    println!("server {config:?}");
    let reports = match StaticServer::new(config).reconcile(&options).await {
        Ok(reports) => reports,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::FAILURE;
        }
    };
    let failed = print(&reports, options.apply);
    if failed > 0 {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}

/// One line per database that is not already hardened, then a summary;
/// returns how many failed.
fn print(reports: &[DatabaseReport], applied: bool) -> usize {
    let (mut done, mut pending, mut fixed, mut stopped, mut failed) = (0, 0, 0, 0, 0);
    for report in reports {
        let (label, counter) = match &report.outcome {
            Outcome::Hardened => ("ok", &mut done),
            Outcome::Pending => ("would harden", &mut pending),
            Outcome::Fixed => ("hardened", &mut fixed),
            Outcome::FixedWhileStopped => (
                "hardened (stopped: in-database steps skipped)",
                &mut stopped,
            ),
            Outcome::Failed(_) => ("FAILED", &mut failed),
        };
        *counter += 1;
        if report.outcome == Outcome::Hardened {
            continue;
        }
        let mut line = format!("{}: {label}", report.database);
        if !report.gaps.is_empty() {
            line.push_str(&format!(" [{}]", report.gaps.join("; ")));
        }
        if let Outcome::Failed(why) = &report.outcome {
            line.push_str(&format!(" - {why}"));
        }
        println!("{line}");
    }
    println!(
        "{} databases: {done} already hardened, {pending} to harden, {fixed} hardened, {stopped} hardened while stopped, {failed} failed",
        reports.len()
    );
    if !applied && pending > 0 {
        println!("dry run: nothing changed (rerun with --apply)");
    }
    failed
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flags() {
        let args = |a: &[&str]| a.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(parse(&args(&[])).unwrap(), ReconcileOptions::default());
        let o = parse(&args(&["--apply", "--database", "db_1"])).unwrap();
        assert!(o.apply && !o.all && o.only.as_deref() == Some("db_1"));
        assert!(parse(&args(&["--database"])).is_err());
        assert!(parse(&args(&["--force"])).is_err());
    }
}
