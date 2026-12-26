//! Tests for the JSON-RPC 2.0 layer.

use crate::rpc::{
    failure, parse_incoming, success, Id, Incoming, RpcError, INVALID_REQUEST, PARSE_ERROR,
};
use crate::{parse, Json};

fn rejected(text: &str) -> (Option<Id>, i64, String) {
    match parse_incoming(text) {
        Ok(m) => panic!("should be rejected: {text:?} gave {m:?}"),
        Err(r) => (r.id, r.error.code, r.error.message),
    }
}

#[test]
fn a_request_has_id_method_and_params() {
    let m = parse_incoming(r#"{"jsonrpc":"2.0","id":7,"method":"ping","params":{"a":1}}"#).unwrap();
    assert_eq!(
        m,
        Incoming::Request {
            id: Id::Int(7),
            method: "ping".into(),
            params: Some(parse(r#"{"a":1}"#).unwrap()),
        }
    );
}

#[test]
fn string_ids_are_kept_and_params_are_optional() {
    let m = parse_incoming(r#"{"jsonrpc":"2.0","id":"abc","method":"ping"}"#).unwrap();
    assert_eq!(
        m,
        Incoming::Request {
            id: Id::Str("abc".into()),
            method: "ping".into(),
            params: None
        }
    );
}

#[test]
fn a_message_without_id_is_a_notification() {
    let m = parse_incoming(r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#).unwrap();
    assert_eq!(
        m,
        Incoming::Notification {
            method: "notifications/initialized".into(),
            params: None
        }
    );
}

#[test]
fn replies_from_the_client_are_recognised_and_ignorable() {
    let ok = parse_incoming(r#"{"jsonrpc":"2.0","id":1,"result":{}}"#).unwrap();
    assert_eq!(ok, Incoming::Reply);
    let bad = parse_incoming(r#"{"jsonrpc":"2.0","id":1,"error":{"code":1,"message":"x"}}"#);
    assert_eq!(bad.unwrap(), Incoming::Reply);
}

#[test]
fn broken_json_is_a_parse_error_with_null_id() {
    let (id, code, _) = rejected(r#"{"jsonrpc":"2.0","id":1,"method":"#);
    assert_eq!((id, code), (None, PARSE_ERROR));
}

#[test]
fn structure_problems_are_invalid_requests() {
    for text in [
        "1",
        "\"x\"",
        "null",
        "{}",
        r#"{"id":1,"method":"ping"}"#,
        r#"{"jsonrpc":"1.0","id":1,"method":"ping"}"#,
        r#"{"jsonrpc":2.0,"id":1,"method":"ping"}"#,
        r#"{"jsonrpc":"2.0","id":1}"#,
        r#"{"jsonrpc":"2.0","id":1,"method":5}"#,
        r#"{"jsonrpc":"2.0","id":1,"method":""}"#,
        r#"{"jsonrpc":"2.0","id":1,"method":"ping","params":5}"#,
        r#"{"jsonrpc":"2.0","id":1,"method":"ping","params":"x"}"#,
        r#"{"jsonrpc":"2.0","id":null,"method":"ping"}"#,
        r#"{"jsonrpc":"2.0","id":1.5,"method":"ping"}"#,
        r#"{"jsonrpc":"2.0","id":true,"method":"ping"}"#,
        r#"{"jsonrpc":"2.0","id":[1],"method":"ping"}"#,
    ] {
        let (_, code, _) = rejected(text);
        assert_eq!(code, INVALID_REQUEST, "{text}");
    }
}

#[test]
fn the_id_of_a_rejected_request_is_echoed_when_it_is_valid() {
    let (id, code, _) = rejected(r#"{"jsonrpc":"1.0","id":9,"method":"ping"}"#);
    assert_eq!((id, code), (Some(Id::Int(9)), INVALID_REQUEST));
    let (id, _, _) = rejected(r#"{"jsonrpc":"2.0","id":"k","method":3}"#);
    assert_eq!(id, Some(Id::Str("k".into())));
    let (id, _, _) = rejected(r#"{"jsonrpc":"2.0","id":1.5,"method":"ping"}"#);
    assert_eq!(id, None);
}

#[test]
fn batches_are_rejected_with_an_explanation() {
    let (id, code, message) = rejected(r#"[{"jsonrpc":"2.0","id":1,"method":"ping"}]"#);
    assert_eq!((id, code), (None, INVALID_REQUEST));
    assert!(message.contains("atch"), "{message}");
    let (_, code, _) = rejected("[]");
    assert_eq!(code, INVALID_REQUEST);
}

#[test]
fn limits_are_enforced_as_invalid_requests() {
    let deep = format!(
        r#"{{"jsonrpc":"2.0","id":1,"method":"ping","params":{}1{}}}"#,
        "[".repeat(40),
        "]".repeat(40)
    );
    assert_eq!(rejected(&deep).1, INVALID_REQUEST);
    let big = format!(
        r#"{{"jsonrpc":"2.0","id":1,"method":"ping","params":{{"x":"{}"}}}}"#,
        "a".repeat(2 << 20)
    );
    assert_eq!(rejected(&big).1, INVALID_REQUEST);
}

#[test]
fn the_limit_values_are_the_documented_ones() {
    let l = crate::rpc::request_limits();
    assert_eq!(
        (l.max_bytes, l.max_depth, l.max_items, l.max_string),
        (1 << 20, 32, 10_000, 256 << 10)
    );
}

#[test]
fn a_depth_just_inside_the_limit_is_accepted() {
    let nested = format!(
        r#"{{"jsonrpc":"2.0","id":1,"method":"ping","params":{}1{}}}"#,
        "[".repeat(30),
        "]".repeat(30)
    );
    assert!(parse_incoming(&nested).is_ok());
}

#[test]
fn responses_follow_the_spec() {
    let ok = success(&Id::Int(3), Json::Object(vec![]));
    assert_eq!(
        ok,
        parse(r#"{"jsonrpc":"2.0","id":3,"result":{}}"#).unwrap()
    );
    let err = failure(
        Some(&Id::Str("a".into())),
        &RpcError::new(-32601, "Method not found"),
    );
    assert_eq!(
        err,
        parse(r#"{"jsonrpc":"2.0","id":"a","error":{"code":-32601,"message":"Method not found"}}"#)
            .unwrap()
    );
    let anonymous = failure(None, &RpcError::new(PARSE_ERROR, "Parse error"));
    assert_eq!(anonymous.get("id"), Some(&Json::Null));
}

#[test]
fn error_data_is_carried() {
    let e = RpcError::new(-32602, "bad").with_data(Json::Str("why".into()));
    let out = failure(Some(&Id::Int(1)), &e);
    assert_eq!(
        out.get("error").and_then(|x| x.get("data")),
        Some(&Json::Str("why".into()))
    );
}

#[test]
fn the_error_codes_are_the_standard_ones() {
    use crate::rpc::{INTERNAL_ERROR, INVALID_PARAMS, METHOD_NOT_FOUND};
    assert_eq!(
        [
            PARSE_ERROR,
            INVALID_REQUEST,
            METHOD_NOT_FOUND,
            INVALID_PARAMS,
            INTERNAL_ERROR
        ],
        [-32700, -32600, -32601, -32602, -32603]
    );
}
