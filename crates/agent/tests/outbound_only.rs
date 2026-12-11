//! P-BOUNDARY-01 by construction: the agent links no server code and opens no
//! listening socket. The e2e suite also inspects a running agent's sockets.

#[test]
fn tonic_is_linked_without_its_server_half() {
    let manifest: toml::Value =
        toml::from_str(include_str!("../Cargo.toml")).expect("Cargo.toml parses");
    let tonic = &manifest["dependencies"]["tonic"];
    assert_eq!(tonic["default-features"].as_bool(), Some(false));
    let features: Vec<&str> = tonic["features"]
        .as_array()
        .expect("tonic features")
        .iter()
        .filter_map(|f| f.as_str())
        .collect();
    for server in ["server", "router", "transport"] {
        assert!(!features.contains(&server), "tonic feature {server}");
    }
    let deps = manifest["dependencies"].as_table().expect("dependencies");
    for server_crate in ["axum", "hyper", "warp", "actix-web", "tiny_http"] {
        assert!(!deps.contains_key(server_crate), "{server_crate}");
    }
}

#[test]
fn no_source_file_binds_a_socket() {
    let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut stack = vec![src];
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(&dir).expect("read src") {
            let path = entry.expect("entry").path();
            if path.is_dir() {
                stack.push(path);
                continue;
            }
            let text = std::fs::read_to_string(&path).expect("read file");
            for needle in ["TcpListener", "UdpSocket", "UnixListener", ".bind("] {
                assert!(!text.contains(needle), "{} uses {needle}", path.display());
            }
        }
    }
}
