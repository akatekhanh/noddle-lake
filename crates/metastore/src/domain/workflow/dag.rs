//! The task graph (business-spec workflows rule 1): unique keys, known
//! dependencies, no cycles; a topological order, and what lies downstream
//! of a set of tasks (repair).

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use lake_kernel::domain::DomainError;

use super::settings::WorkflowTask;

fn invalid(msg: impl Into<String>) -> DomainError {
    DomainError::Invalid(msg.into())
}

/// Task indexes in an order where every task follows its dependencies
/// (Kahn's algorithm, ties in declaration order). Refuses duplicate keys,
/// unknown or repeated dependencies, self-dependencies and cycles.
pub fn order(tasks: &[WorkflowTask]) -> Result<Vec<usize>, DomainError> {
    let mut index: BTreeMap<&str, usize> = BTreeMap::new();
    for (i, t) in tasks.iter().enumerate() {
        if index.insert(t.key.as_str(), i).is_some() {
            return Err(invalid(format!("task key {} is used twice", t.key)));
        }
    }
    let mut waiting = vec![0usize; tasks.len()];
    let mut dependents: Vec<Vec<usize>> = vec![Vec::new(); tasks.len()];
    for (i, t) in tasks.iter().enumerate() {
        let mut seen = BTreeSet::new();
        for dep in &t.depends_on {
            let Some(&d) = index.get(dep.as_str()) else {
                return Err(invalid(format!(
                    "task {} depends on unknown task {dep}",
                    t.key
                )));
            };
            if d == i {
                return Err(invalid(format!("task {} depends on itself", t.key)));
            }
            if !seen.insert(d) {
                return Err(invalid(format!("task {} lists {dep} twice", t.key)));
            }
            waiting[i] += 1;
            dependents[d].push(i);
        }
    }
    let mut ready: VecDeque<usize> = (0..tasks.len()).filter(|i| waiting[*i] == 0).collect();
    let mut out = Vec::with_capacity(tasks.len());
    while let Some(i) = ready.pop_front() {
        out.push(i);
        for &next in &dependents[i] {
            waiting[next] -= 1;
            if waiting[next] == 0 {
                ready.push_back(next);
            }
        }
    }
    if out.len() == tasks.len() {
        return Ok(out);
    }
    let stuck: Vec<&str> = (0..tasks.len())
        .filter(|i| waiting[*i] > 0)
        .map(|i| tasks[i].key.as_str())
        .collect();
    Err(invalid(format!("tasks form a cycle: {}", stuck.join(", "))))
}

/// `roots` and every task that depends on one of them, directly or not.
pub fn downstream(tasks: &[WorkflowTask], roots: &BTreeSet<String>) -> BTreeSet<String> {
    let mut out = roots.clone();
    let mut queue: VecDeque<String> = roots.iter().cloned().collect();
    while let Some(key) = queue.pop_front() {
        for t in tasks {
            if t.depends_on.contains(&key) && out.insert(t.key.clone()) {
                queue.push_back(t.key.clone());
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::super::settings::{RunIf, TaskKind};
    use super::*;

    fn task(key: &str, deps: &[&str]) -> WorkflowTask {
        WorkflowTask {
            key: key.into(),
            kind: TaskKind::Sql,
            depends_on: deps.iter().map(|d| d.to_string()).collect(),
            run_if: RunIf::AllSucceeded,
            compute_id: None,
            sql: Some("SELECT 1".into()),
            catalog: Some("c".into()),
            target_id: None,
            max_retries: 0,
            retry_delay_seconds: 0,
            timeout_seconds: 0,
        }
    }

    fn keys(tasks: &[WorkflowTask], order: &[usize]) -> Vec<String> {
        order.iter().map(|i| tasks[*i].key.clone()).collect()
    }

    #[test]
    fn dependencies_come_first() {
        let tasks = vec![
            task("load", &["extract"]),
            task("report", &["load", "check"]),
            task("extract", &[]),
            task("check", &["extract"]),
        ];
        let o = order(&tasks).unwrap();
        assert_eq!(keys(&tasks, &o), ["extract", "load", "check", "report"]);
    }

    #[test]
    fn cycles_and_bad_edges_are_refused() {
        let cycle = vec![
            task("a", &["c"]),
            task("b", &["a"]),
            task("c", &["b"]),
            task("d", &[]),
        ];
        let err = order(&cycle).unwrap_err().to_string();
        assert!(
            err.contains("cycle") && err.contains('a') && !err.contains('d'),
            "{err}"
        );
        assert!(order(&[task("a", &["a"])]).is_err(), "self");
        assert!(order(&[task("a", &["zz"])]).is_err(), "unknown");
        assert!(
            order(&[task("a", &[]), task("b", &["a", "a"])]).is_err(),
            "repeated"
        );
    }

    #[test]
    fn downstream_is_transitive() {
        let tasks = vec![
            task("a", &[]),
            task("b", &["a"]),
            task("c", &["b"]),
            task("d", &[]),
            task("e", &["d", "b"]),
        ];
        let roots = BTreeSet::from(["b".to_string()]);
        let d: Vec<String> = downstream(&tasks, &roots).into_iter().collect();
        assert_eq!(d, ["b", "c", "e"]);
    }
}
