//! Options of a KAFKA connection (business-spec streaming, ADR-031): a
//! Kafka-protocol broker - Redpanda or Apache Kafka. Only non-secret
//! options live here; the SASL password is the `sasl_password` secret
//! option, which putConnectionSecrets keeps in the data plane
//! (P-BOUNDARY-01).

use std::collections::BTreeMap;

use lake_kernel::domain::DomainError;

/// Every option a KAFKA connection may carry; anything else is refused, so
/// a misspelt option fails at create instead of at the first run.
pub const KAFKA_OPTIONS: [&str; 6] = [
    "bootstrap_servers",
    "security_protocol",
    "sasl_mechanism",
    "flavor",
    "schema_registry_url",
    "username",
];

/// business-spec streaming.connection.security_protocols.
pub const SECURITY_PROTOCOLS: [&str; 4] = ["PLAINTEXT", "SASL_PLAINTEXT", "SSL", "SASL_SSL"];

/// business-spec streaming.connection.sasl_mechanisms.
pub const SASL_MECHANISMS: [&str; 3] = ["PLAIN", "SCRAM-SHA-256", "SCRAM-SHA-512"];

/// business-spec streaming.brokers.
pub const FLAVORS: [&str; 2] = ["redpanda", "kafka"];

/// At most this many bootstrap brokers.
const MAX_BROKERS: usize = 16;

fn invalid(msg: impl Into<String>) -> DomainError {
    DomainError::Invalid(msg.into())
}

/// One `host:port` of bootstrap_servers.
fn check_broker(raw: &str) -> Result<(), DomainError> {
    let bad = || invalid(format!("bootstrap_servers entry {raw:?} is not host:port"));
    let (host, port) = raw.rsplit_once(':').ok_or_else(bad)?;
    let host_ok = !host.is_empty()
        && host
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | '[' | ']' | ':'));
    match port.parse::<u16>() {
        Ok(p) if p > 0 && host_ok => Ok(()),
        _ => Err(bad()),
    }
}

fn one_of(key: &str, value: &str, allowed: &[&str]) -> Result<(), DomainError> {
    if allowed.contains(&value) {
        Ok(())
    } else {
        Err(invalid(format!(
            "{key} {value} is not one of {}",
            allowed.join(", ")
        )))
    }
}

/// The rules of a KAFKA connection's options: bootstrap_servers is a list
/// of up to 16 `host:port`; security_protocol (default PLAINTEXT),
/// sasl_mechanism and flavor come from their lists; a SASL protocol needs
/// sasl_mechanism and username, any other refuses them; a schema registry
/// URL is http or https.
pub fn check_kafka_options(options: &BTreeMap<String, String>) -> Result<(), DomainError> {
    if let Some(key) = options
        .keys()
        .find(|k| !KAFKA_OPTIONS.contains(&k.as_str()))
    {
        return Err(invalid(format!(
            "option {key} is not a KAFKA option ({})",
            KAFKA_OPTIONS.join(", ")
        )));
    }
    let get = |k: &str| options.get(k).map(|v| v.trim()).filter(|v| !v.is_empty());
    let servers = get("bootstrap_servers")
        .ok_or_else(|| invalid("a KAFKA connection needs option bootstrap_servers"))?;
    let brokers: Vec<&str> = servers.split(',').map(str::trim).collect();
    if brokers.len() > MAX_BROKERS {
        return Err(invalid(format!(
            "bootstrap_servers lists more than {MAX_BROKERS} brokers"
        )));
    }
    for broker in brokers {
        check_broker(broker)?;
    }
    let protocol = get("security_protocol").unwrap_or("PLAINTEXT");
    one_of("security_protocol", protocol, &SECURITY_PROTOCOLS)?;
    let sasl = protocol.starts_with("SASL_");
    match (sasl, get("sasl_mechanism"), get("username")) {
        (true, Some(m), Some(_)) => one_of("sasl_mechanism", m, &SASL_MECHANISMS)?,
        (true, _, _) => {
            return Err(invalid(format!(
                "security_protocol {protocol} needs options sasl_mechanism and username"
            )));
        }
        (false, None, None) => {}
        (false, _, _) => {
            return Err(invalid(format!(
                "sasl_mechanism and username apply to SASL protocols only, not {protocol}"
            )));
        }
    }
    if let Some(flavor) = get("flavor") {
        one_of("flavor", flavor, &FLAVORS)?;
    }
    if let Some(url) = get("schema_registry_url")
        && !(url.starts_with("http://") || url.starts_with("https://"))
    {
        return Err(invalid("schema_registry_url must be an http or https URL"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn opts(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    }

    #[test]
    fn plaintext_needs_only_brokers() {
        assert!(check_kafka_options(&opts(&[("bootstrap_servers", "127.0.0.1:19092")])).is_ok());
        let two = opts(&[
            ("bootstrap_servers", "b1.example:9092, b2.example:9092"),
            ("flavor", "redpanda"),
            ("schema_registry_url", "http://127.0.0.1:18081"),
        ]);
        assert!(check_kafka_options(&two).is_ok());
        assert!(check_kafka_options(&opts(&[])).is_err(), "no brokers");
        for bad in [
            "b1", "b1:", ":9092", "b1:0", "b1:99999", "b 1:9092", "b1:9092,",
        ] {
            let o = opts(&[("bootstrap_servers", bad)]);
            assert!(check_kafka_options(&o).is_err(), "{bad}");
        }
    }

    #[test]
    fn enums_and_unknown_options_are_refused() {
        let base = [("bootstrap_servers", "b:9092")];
        for (k, v) in [
            ("security_protocol", "TLS"),
            ("flavor", "pulsar"),
            ("schema_registry_url", "ftp://x"),
            ("group_id", "g"),
        ] {
            let mut o = opts(&base);
            o.insert(k.into(), v.into());
            assert!(check_kafka_options(&o).is_err(), "{k}={v}");
        }
    }

    #[test]
    fn sasl_needs_a_mechanism_and_a_user_and_nothing_else_takes_them() {
        let sasl = [
            ("bootstrap_servers", "b:9092"),
            ("security_protocol", "SASL_SSL"),
            ("sasl_mechanism", "SCRAM-SHA-512"),
            ("username", "ingest"),
        ];
        assert!(check_kafka_options(&opts(&sasl)).is_ok());
        assert!(check_kafka_options(&opts(&sasl[..3])).is_err(), "no user");
        let mut wrong = opts(&sasl);
        wrong.insert("sasl_mechanism".into(), "GSSAPI".into());
        assert!(check_kafka_options(&wrong).is_err());
        let plain = [
            ("bootstrap_servers", "b:9092"),
            ("security_protocol", "SSL"),
            ("username", "x"),
        ];
        assert!(check_kafka_options(&opts(&plain)).is_err());
    }
}
