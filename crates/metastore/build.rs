//! Compiles contracts/agent.proto twice: the server half for the metastore
//! (the control plane only accepts agent streams, P-AGENT-01) and the client
//! half into OUT_DIR/client, which only the tests include.

use std::path::PathBuf;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let contracts = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR")?).join("../../contracts");
    let proto = contracts.join("agent.proto");
    println!("cargo:rerun-if-changed={}", proto.display());
    let out = PathBuf::from(std::env::var("OUT_DIR")?);
    for (dir, server) in [("server", true), ("client", false)] {
        let target = out.join(dir);
        std::fs::create_dir_all(&target)?;
        tonic_prost_build::configure()
            .build_server(server)
            .build_client(!server)
            // No generated `connect` constructor: it clashes with the Connect rpc.
            .build_transport(false)
            .out_dir(&target)
            .compile_protos(&[&proto], &[&contracts])?;
    }
    Ok(())
}
