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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::config::TrafficRoute;

    fn config(split: &[(&str, u8)]) -> ServingConfig {
        let entity = |n: &str| ServedEntity {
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
}
