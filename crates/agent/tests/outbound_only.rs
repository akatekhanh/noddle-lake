//! P-BOUNDARY-01 by construction: the agent links no gRPC server code and
//! listens on nothing but loopback. Its one listener, the hybrid catalog
//! proxy, lives in a single file and binds 127.0.0.1 from a port alone. The
//! e2e suite also inspects a running agent's sockets in both modes.

/// The only source file allowed to open a listening socket.
const LISTENER_FILE: &str = "adapters/proxy/listen.rs";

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
    for server_crate in ["axum", "warp", "actix-web", "tiny_http"] {
        assert!(!deps.contains_key(server_crate), "{server_crate}");
    }
    // hyper serves the loopback proxy: HTTP/1 only, no HTTP/2 server.
    let hyper: Vec<&str> = deps["hyper"]["features"]
        .as_array()
        .expect("hyper features")
        .iter()
        .filter_map(|f| f.as_str())
        .collect();
    assert_eq!(hyper, vec!["server", "http1"]);
}

#[test]
fn only_the_proxy_listener_binds_and_it_binds_loopback() {
    let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut stack = vec![src.clone()];
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(&dir).expect("read src") {
            let path = entry.expect("entry").path();
            if path.is_dir() {
                stack.push(path);
                continue;
            }
            let text = std::fs::read_to_string(&path).expect("read file");
            let relative = path.strip_prefix(&src).expect("under src");
            let is_listener = relative == std::path::Path::new(LISTENER_FILE);
            for needle in ["UdpSocket", "UnixListener", "TcpSocket", "socket2"] {
                assert!(!text.contains(needle), "{} uses {needle}", path.display());
            }
            for needle in ["TcpListener", "bind("] {
                assert!(
                    is_listener || !text.contains(needle),
                    "{} uses {needle}",
                    path.display()
                );
            }
        }
    }
    let listener = std::fs::read_to_string(src.join(LISTENER_FILE)).expect("listener file");
    assert_eq!(listener.matches("bind(").count(), 1);
    assert!(
        listener.contains("TcpListener::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, port)))"),
        "the proxy must bind 127.0.0.1 from a port alone"
    );
}
