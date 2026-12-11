//! Generates the AgentControl client from contracts/agent.proto (client only).

fn main() -> std::io::Result<()> {
    let proto = "../../contracts/agent.proto";
    println!("cargo:rerun-if-changed={proto}");
    tonic_prost_build::configure()
        .build_server(false)
        .build_client(true)
        // The rpc is named Connect; skip the transport constructor of the same name.
        .build_transport(false)
        .compile_protos(&[proto], &["../../contracts"])
}
