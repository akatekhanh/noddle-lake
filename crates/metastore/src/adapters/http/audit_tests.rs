use super::*;

#[test]
fn error_codes_come_from_every_surface() {
    assert_eq!(
        code_of(&json!({ "error_code": "NOT_FOUND", "message": "x" })).as_deref(),
        Some("NOT_FOUND")
    );
    assert_eq!(
        code_of(&json!({ "error": { "type": "ForbiddenException", "code": 403 } })).as_deref(),
        Some("ForbiddenException")
    );
    assert_eq!(
        code_of(&json!({ "scimType": "uniqueness", "status": "409" })).as_deref(),
        Some("uniqueness")
    );
    assert_eq!(code_of(&json!({ "detail": "gone" })), None);
}

#[test]
fn every_route_has_a_service_and_marked_bodies_are_routes() {
    for r in all_routes() {
        assert!(service_of(r.operation).is_some(), "{}", r.operation);
    }
    for op in audited_bodies() {
        assert!(all_routes().any(|r| r.operation == *op), "{op}");
    }
    assert!(is_api("/api/1.0/lake/me") && !is_api("/apis") && !is_api("/health"));
}
