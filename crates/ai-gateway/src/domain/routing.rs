//! Traffic split: a roll in 0..100 picks the served entity whose cumulative
//! percentage first exceeds it. With no split, a single entity takes all.

use super::config::{ServedEntity, ServingConfig};

/// The served entity a roll (0..100) lands on.
pub fn pick(config: &ServingConfig, roll: u8) -> Option<&ServedEntity> {
    if config.traffic.is_empty() {
        return match config.served_entities.as_slice() {
            [only] => Some(only),
            _ => None,
        };
    }
    let roll = u32::from(roll % 100);
    let mut total = 0u32;
    for route in &config.traffic {
        total += u32::from(route.percentage);
        if roll < total {
            return config
                .served_entities
                .iter()
                .find(|e| e.name == route.served_entity);
        }
    }
    None
}

/// The entities to try, in order: the one the roll picks, then the
/// endpoint's fallback list (each once).
pub fn candidates(config: &ServingConfig, roll: u8) -> Vec<&ServedEntity> {
    let mut out: Vec<&ServedEntity> = pick(config, roll).into_iter().collect();
    for name in &config.fallback {
        if out.iter().any(|e| &e.name == name) {
            continue;
        }
        if let Some(e) = config.served_entities.iter().find(|e| &e.name == name) {
            out.push(e);
        }
    }
    out
}

/// Whether a provider status lets the next candidate try (429 or 5xx).
pub fn falls_back(status: u16) -> bool {
    status == 429 || status >= 500
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::config::TrafficRoute;

    fn config(split: &[(&str, u8)]) -> ServingConfig {
        let entity = |n: &str| ServedEntity {
            agent: None,
            entity_type: None,
            name: n.into(),
            entity_name: Some("c".into()),
            external_model: None,
        };
        ServingConfig {
            served_entities: vec![entity("a"), entity("b")],
            traffic: split
                .iter()
                .map(|(n, p)| TrafficRoute {
                    served_entity: (*n).into(),
                    percentage: *p,
                })
                .collect(),
            rate_limits: vec![],
            usage_tracking: true,
            payload_logging: false,
            guardrails: None,
            fallback: vec![],
        }
    }

    #[test]
    fn splits_by_cumulative_percentage() {
        let c = config(&[("a", 30), ("b", 70)]);
        assert_eq!(pick(&c, 0).unwrap().name, "a");
        assert_eq!(pick(&c, 29).unwrap().name, "a");
        assert_eq!(pick(&c, 30).unwrap().name, "b");
        assert_eq!(pick(&c, 99).unwrap().name, "b");
        let counts = (0..100u8)
            .filter(|r| pick(&c, *r).unwrap().name == "a")
            .count();
        assert_eq!(counts, 30);
    }

    #[test]
    fn zero_percent_never_serves_and_one_entity_needs_no_split() {
        let c = config(&[("a", 0), ("b", 100)]);
        assert!((0..100u8).all(|r| pick(&c, r).unwrap().name == "b"));
        let mut one = config(&[]);
        assert!(pick(&one, 5).is_none(), "two entities need a split");
        one.served_entities.truncate(1);
        assert_eq!(pick(&one, 5).unwrap().name, "a");
    }

    // covers("AC-AI13-02")
    #[test]
    fn the_fallback_list_follows_the_pick_without_repeats() {
        let mut c = config(&[("a", 30), ("b", 70)]);
        c.fallback = vec!["a".into(), "b".into(), "z".into()];
        let names = |roll| -> Vec<String> {
            candidates(&c, roll)
                .iter()
                .map(|e| e.name.clone())
                .collect()
        };
        assert_eq!(names(10), ["a", "b"]);
        assert_eq!(names(50), ["b", "a"]);
        assert!(falls_back(429) && falls_back(503) && !falls_back(400) && !falls_back(200));
    }
}
