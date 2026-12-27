//! Fuzz-lite: damaged requests never panic, and what still parses writes back to the same value.

use atlas_core::fuzz::mutations;

use crate::{parse, write};

const SAMPLE: &str = r#"{"jsonrpc":"2.0","id":7,"method":"tools/call","params":{"name":"docs.search","arguments":{"q":"snow","limit":10,"exact":true,"tags":["a",null,1.5,-2e3]}}}"#;

#[test]
fn damaged_requests_never_panic_and_what_parses_round_trips() {
    let mut parsed = 0_u32;
    for bytes in mutations(SAMPLE.as_bytes(), 50_000) {
        let text = String::from_utf8_lossy(&bytes);
        if let Ok(value) = parse(&text) {
            parsed += 1;
            let written = write(&value).expect("a parsed value can be written");
            assert_eq!(
                parse(&written).unwrap(),
                value,
                "round trip changed {text:?}"
            );
        }
    }
    assert!(parsed > 100, "only {parsed} damaged requests still parse");
}

mod rpc_fuzz {
    use atlas_core::fuzz::mutations;

    use crate::docs_fs::DocsRoot;
    use crate::docs_tools::DocsTools;
    use crate::rpc::{parse_incoming, Incoming};
    use crate::server::Server;
    use crate::test_support::{sample_docs, TempTree};
    use crate::{parse, Json};

    const REQUEST: &str = r#"{"jsonrpc":"2.0","id":7,"method":"tools/call","params":{"name":"docs.search","arguments":{"query":"snow","limit":10}}}"#;

    #[test]
    fn damaged_messages_are_classified_without_panics() {
        let (mut requests, mut rejected) = (0_u32, 0_u32);
        for bytes in mutations(REQUEST.as_bytes(), 50_000) {
            let text = String::from_utf8_lossy(&bytes);
            match parse_incoming(&text) {
                Ok(Incoming::Request { .. }) => requests += 1,
                Ok(_) => {}
                Err(rejection) => {
                    rejected += 1;
                    assert!(
                        [-32700, -32600].contains(&rejection.error.code),
                        "{text:?} gave {}",
                        rejection.error.code
                    );
                }
            }
        }
        assert!(
            requests > 100,
            "only {requests} damaged requests still parse"
        );
        assert!(rejected > 100, "only {rejected} were rejected");
    }

    fn open_server(t: &TempTree) -> Server<DocsTools> {
        let mut server = Server::new(DocsTools::new(
            DocsRoot::open(&t.path().join("docs")).unwrap(),
        ));
        server.handle_line(
            r#"{"jsonrpc":"2.0","id":0,"method":"initialize","params":{"protocolVersion":"2025-06-18"}}"#,
        );
        server
    }

    #[test]
    fn the_server_always_answers_with_valid_json_rpc() {
        let t = sample_docs();
        let mut server = open_server(&t);
        let mut answered = 0_u32;
        for bytes in mutations(REQUEST.as_bytes(), 20_000) {
            let text = String::from_utf8_lossy(&bytes);
            if let Some(reply) = server.handle_line(&text) {
                answered += 1;
                let value = parse(&reply).expect("a reply is valid JSON");
                assert_eq!(value.get("jsonrpc"), Some(&Json::Str("2.0".into())));
                assert_ne!(value.get("result").is_some(), value.get("error").is_some());
            }
        }
        assert!(answered > 1000, "only {answered} answers");
    }

    #[test]
    fn damaged_paths_never_reach_a_file_outside_the_folder() {
        let t = sample_docs();
        t.file("secret.md", "# TOP-SECRET-MARKER\n");
        let mut server = open_server(&t);
        let seeds = [
            r#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"docs.read","arguments":{"path":"../secret.md"}}}"#,
            r#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"docs.read","arguments":{"path":"modules/../../secret"}}}"#,
            r#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"docs.error","arguments":{"code":"ATL-SIM-0008"}}}"#,
        ];
        for seed in seeds {
            for bytes in mutations(seed.as_bytes(), 10_000) {
                let text = String::from_utf8_lossy(&bytes);
                if let Some(reply) = server.handle_line(&text) {
                    assert!(!reply.contains("TOP-SECRET-MARKER"), "{text:?} leaked");
                }
            }
        }
    }
}
