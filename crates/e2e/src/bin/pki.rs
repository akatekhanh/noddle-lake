//! lake-dev-pki: a development certificate authority for the agent stream
//! (P-AGENT-01). Writes into the gitignored `dev/pki/`:
//!
//!   ca.pem / ca-key.pem          the dev CA
//!   server.pem / server-key.pem  the control plane's AgentControl server
//!                                (SAN localhost, 127.0.0.1)
//!   agent-N.pem / agent-N-key.pem  one client certificate per agent;
//!                                the CN is the agent id
//!   agent-<id>.pem / -key.pem    agents issued by name (`agent <id>`),
//!                                re-issued with every new set
//!   grant-signing-key.pem        hybrid: the control plane's Ed25519 key
//!                                for storage grants (PKCS#8)
//!   grant-public-key.pem         hybrid: its public half (SPKI), which the
//!                                agents verify grants with
//!
//! Idempotent: a complete set that is valid for more than two more days is
//! kept as is; anything else regenerates the whole set (the CA key is never
//! reused across sets). Prints the LAKE_AGENT_TLS_* lines per process and the
//! LAKE_GRANT_SIGNING_KEY (metastore) / LAKE_GRANT_PUBLIC_KEY (agent) lines.
//!
//!   dev/pki.sh                 # agents agent-1, agent-2
//!   dev/pki.sh --agents 3      # agent-1 .. agent-3
//!   dev/pki.sh --force         # always regenerate
//!   dev/pki.sh agent byoc      # also agent-byoc (CN agent-byoc); an id that
//!                              # already starts with agent- is kept as is

use anyhow::{Context, Result, bail};
use lake_e2e::harness::env::repo_root;
use lake_e2e::pki::{self, GRANT_PUBLIC_KEY, GRANT_SIGNING_KEY};
use std::path::Path;

const USAGE: &str = "usage: lake-dev-pki [--agents N] [--force] | lake-dev-pki agent <id>";

struct Options {
    agents: u32,
    force: bool,
    /// `agent <id>`: issue this one agent (and the set when missing).
    named: Option<String>,
}

fn main() -> Result<()> {
    let options = parse_options()?;
    let dir = repo_root().join("dev/pki");
    if let Some(id) = &options.named {
        let name = pki::add_named_agent(&dir, options.agents, id)?;
        eprintln!("dev/pki: {name} is issued");
        print_agent(&dir, &name);
        return Ok(());
    }
    if pki::ensure(&dir, options.agents, options.force)? {
        let n = pki::agent_names(&dir, options.agents).len();
        eprintln!("dev/pki: issued a new CA, server and {n} agent certificates");
    } else {
        eprintln!("dev/pki: certificates are current; nothing to do");
    }
    print_env(&dir, options.agents);
    Ok(())
}

fn parse_options() -> Result<Options> {
    let mut options = Options {
        agents: 2,
        force: false,
        named: None,
    };
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--force" => options.force = true,
            "--agents" => {
                let value = args.next().context("--agents needs a number")?;
                options.agents = value.parse().context("--agents needs a number")?;
            }
            "agent" => {
                let id = args.next().context("agent needs an id")?;
                options.named = Some(id);
            }
            other => bail!("unknown argument {other}; {USAGE}"),
        }
    }
    if options.force && options.named.is_some() {
        bail!("--force cannot be combined with agent <id>; {USAGE}");
    }
    Ok(options)
}

fn print_agent(dir: &Path, name: &str) {
    let path = |file: &str| dir.join(file).display().to_string();
    println!("# lake-agent {name} (client certificate; CN = agent id)");
    println!("LAKE_AGENT_TLS_CA={}", path("ca.pem"));
    println!("LAKE_AGENT_TLS_CERT={}", path(&format!("{name}.pem")));
    println!("LAKE_AGENT_TLS_KEY={}", path(&format!("{name}-key.pem")));
}

/// The metastore reads LAKE_AGENT_SERVER_TLS_*; each agent reads LAKE_AGENT_TLS_*
/// with its own files, so agent lines go in that agent's environment.
fn print_env(dir: &Path, agents: u32) {
    let path = |name: &str| dir.join(name).display().to_string();
    println!("# lake-metastore (AgentControl server; requires client certificates from this CA)");
    println!("LAKE_AGENT_SERVER_TLS_CA={}", path("ca.pem"));
    println!("LAKE_AGENT_SERVER_TLS_CERT={}", path("server.pem"));
    println!("LAKE_AGENT_SERVER_TLS_KEY={}", path("server-key.pem"));
    println!("# lake-metastore, LAKE_DEPLOYMENT_MODE=hybrid only (signs storage grants)");
    println!("LAKE_GRANT_SIGNING_KEY={}", path(GRANT_SIGNING_KEY));
    println!("# lake-agent, LAKE_DEPLOYMENT_MODE=hybrid only (verifies storage grants)");
    println!("LAKE_GRANT_PUBLIC_KEY={}", path(GRANT_PUBLIC_KEY));
    for name in pki::agent_names(dir, agents) {
        print_agent(dir, &name);
    }
}
