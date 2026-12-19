//! Protocol conformance of the MCP layer: parsing, era selection, the
//! current revision's header validation, and result and error shapes.

use super::*;

fn request(body: Value) -> Request {
    match parse(body.to_string().as_bytes()).unwrap() {
        Incoming::Request(r) => r,
        Incoming::Notification(m) => panic!("notification {m}"),
    }
}

fn modern_meta() -> Value {
    json!({ META_VERSION: MODERN, META_CAPABILITIES: {}, "io.modelcontextprotocol/clientInfo": {"name": "c", "version": "1"} })
}

fn modern_headers(method: &str, name: Option<&str>) -> McpHeaders {
    McpHeaders {
        protocol_version: Some(MODERN.into()),
        method: Some(method.into()),
        name: name.map(String::from),
    }
}

#[test]
fn parses_requests_and_notifications_and_refuses_the_rest() {
    let r = request(json!({"jsonrpc": "2.0", "id": 7, "method": "tools/list"}));
    assert_eq!((r.id.clone(), r.method.as_str()), (json!(7), "tools/list"));
    assert!(r.params.is_empty());
    let n = parse(br#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#).unwrap();
    assert_eq!(
        n,
        Incoming::Notification("notifications/initialized".into())
    );
    let code_of = |body: &[u8]| parse(body).unwrap_err().code;
    assert_eq!(code_of(b"{not json"), code::PARSE_ERROR);
    assert_eq!(
        code_of(br#"[{"jsonrpc":"2.0","id":1,"method":"ping"}]"#),
        code::INVALID_REQUEST
    );
    assert_eq!(
        code_of(br#"{"jsonrpc":"1.0","id":1,"method":"ping"}"#),
        code::INVALID_REQUEST
    );
    assert_eq!(
        code_of(br#"{"jsonrpc":"2.0","id":null,"method":"ping"}"#),
        code::INVALID_REQUEST
    );
    assert_eq!(
        code_of(br#"{"jsonrpc":"2.0","id":1,"result":{}}"#),
        code::INVALID_REQUEST
    );
    assert_eq!(parse(b"{").unwrap_err().http, 400);
}

#[test]
fn initialize_negotiates_a_handshake_revision() {
    let init = |v: &str| {
        request(json!({"jsonrpc": "2.0", "id": 1, "method": "initialize",
                       "params": {"protocolVersion": v, "capabilities": {}, "clientInfo": {"name": "c", "version": "1"}}}))
    };
    let none = McpHeaders::default();
    assert_eq!(
        era(&init("2025-06-18"), &none),
        Ok(Era::Legacy("2025-06-18".into()))
    );
    assert_eq!(
        era(&init("2099-01-01"), &none),
        Ok(Era::Legacy(LEGACY[0].into()))
    );
    let result = initialize_result(LEGACY[0], "hi");
    assert_eq!(result["protocolVersion"], LEGACY[0]);
    assert_eq!(result["capabilities"]["tools"]["listChanged"], false);
    assert_eq!(result["serverInfo"]["name"], SERVER_NAME);
}

#[test]
fn a_request_without_version_metadata_is_a_handshake_era_request() {
    let r = request(json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list"}));
    assert_eq!(
        era(&r, &McpHeaders::default()),
        Ok(Era::Legacy(HEADERLESS.into()))
    );
    let header = McpHeaders {
        protocol_version: Some("2025-11-25".into()),
        ..Default::default()
    };
    assert_eq!(era(&r, &header), Ok(Era::Legacy("2025-11-25".into())));
}

#[test]
fn the_current_revision_validates_its_headers_against_the_body() {
    let call = request(json!({"jsonrpc": "2.0", "id": "a", "method": "tools/call",
        "params": {"name": "execute_sql", "arguments": {}, "_meta": modern_meta()}}));
    assert_eq!(
        era(&call, &modern_headers("tools/call", Some("execute_sql"))),
        Ok(Era::Modern)
    );
    let mismatch = |h: McpHeaders| era(&call, &h).unwrap_err();
    for h in [
        modern_headers("tools/call", Some("other")),
        modern_headers("tools/call", None),
        modern_headers("tools/list", Some("execute_sql")),
        McpHeaders {
            protocol_version: None,
            ..modern_headers("tools/call", Some("execute_sql"))
        },
        McpHeaders {
            method: None,
            ..modern_headers("tools/call", Some("execute_sql"))
        },
        McpHeaders {
            protocol_version: Some("2025-11-25".into()),
            ..modern_headers("tools/call", Some("execute_sql"))
        },
    ] {
        let e = mismatch(h);
        assert_eq!(
            (e.code, e.http),
            (code::HEADER_MISMATCH, 400),
            "{}",
            e.message
        );
    }
    let no_caps = request(json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list",
        "params": {"_meta": {META_VERSION: MODERN}}}));
    let e = era(&no_caps, &modern_headers("tools/list", None)).unwrap_err();
    assert_eq!((e.code, e.http), (code::INVALID_PARAMS, 400));
    let bare = request(json!({"jsonrpc": "2.0", "id": 3, "method": "tools/list"}));
    let e = era(&bare, &modern_headers("tools/list", None)).unwrap_err();
    assert_eq!(
        (e.code, e.http),
        (code::INVALID_PARAMS, 400),
        "modern header, no _meta"
    );
}

#[test]
fn an_unknown_version_lists_the_supported_ones() {
    let r = request(json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list",
        "params": {"_meta": {META_VERSION: "1900-01-01", META_CAPABILITIES: {}}}}));
    let e = era(&r, &McpHeaders::default()).unwrap_err();
    assert_eq!((e.code, e.http), (code::UNSUPPORTED_VERSION, 400));
    let data = e.data.unwrap();
    assert_eq!(data["requested"], "1900-01-01");
    assert_eq!(data["supported"][0], MODERN);
    let body = error(Some(&json!(1)), &unsupported("x"));
    assert_eq!(body["error"]["code"], -32022);
    assert_eq!(body["id"], 1);
}

#[test]
fn modern_results_carry_their_type_and_the_server_identity() {
    let mut m = Map::new();
    m.insert("tools".into(), json!([]));
    let modern = result(&Era::Modern, &json!(1), m.clone());
    assert_eq!(modern["result"]["resultType"], "complete");
    assert_eq!(
        modern["result"]["_meta"][META_SERVER_INFO]["name"],
        SERVER_NAME
    );
    let legacy = result(&Era::Legacy(LEGACY[0].into()), &json!("x"), m);
    assert!(legacy["result"].get("resultType").is_none());
    assert_eq!(legacy["id"], "x");
    let d = discover_result("i");
    assert_eq!(d["supportedVersions"][0], MODERN);
    assert_eq!(
        error(None, &RpcError::new(code::PARSE_ERROR, "Parse error", 400))["id"],
        Value::Null
    );
}

#[test]
fn header_values_decode_base64_sentinels() {
    assert_eq!(decode_header("get_weather").as_deref(), Some("get_weather"));
    assert_eq!(
        decode_header("=?base64?SGVsbG8sIOS4lueVjA==?=").as_deref(),
        Some("Hello, 世界")
    );
    assert_eq!(decode_header("=?base64?!!?="), None);
}

#[test]
fn trace_context_comes_from_meta() {
    let r = request(json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call",
        "params": {"name": "t", "_meta": {"traceparent": "00-0af7651916cd43dd8448eb211c80319c-00f067aa0ba902b7-01"}}}));
    assert!(traceparent(&r).unwrap().starts_with("00-0af7"));
}
