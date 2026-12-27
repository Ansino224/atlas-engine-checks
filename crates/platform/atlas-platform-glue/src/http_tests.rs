//! Tests of the HTTPS request (INS-8). No test leaves this machine: the refusals happen before
//! any call, and the others speak with a server of the test's own on the loopback address.

use std::time::Duration;

use crate::http::{get, HttpError, Request, MAX_HEADER, MAX_URL};

/// Long enough for any answer of a loopback server on a loaded machine: only a guard.
const HANG: Duration = Duration::from_mins(5);

fn request<'a>(url: &'a str, headers: &'a [(&'a str, &'a str)]) -> Request<'a> {
    Request {
        url,
        headers,
        range: None,
        limit: 1024,
        time: HANG,
    }
}

fn refusal(url: &str, headers: &[(&str, &str)]) -> Option<HttpError> {
    get(&request(url, headers)).err()
}

#[test]
fn http_rejects_plain_http() {
    for url in [
        "http://127.0.0.1:1/",
        "HTTP://127.0.0.1:1/",
        "ftp://127.0.0.1:1/",
        "file:///etc/hosts",
        "//127.0.0.1:1/",
        "127.0.0.1",
        " https://127.0.0.1:1/",
        "",
    ] {
        assert_eq!(refusal(url, &[]), Some(HttpError::NotHttps), "{url:?}");
    }
}

#[test]
fn http_rejects_a_bad_address() {
    let long = format!("https://127.0.0.1:1/{}", "a".repeat(MAX_URL));
    for url in [
        "https://",
        "https:///path",
        "https://user@127.0.0.1:1/",
        "https://user:word@127.0.0.1:1/",
        "https://127.0.0.1:1\\@example.invalid/",
        "https://127.0.0.1:0/",
        "https://127.0.0.1:65536/",
        "https://127.0.0.1:/",
        "https://127.0.0.1:+1/",
        "https://[::1]:1/",
        "https://-host/",
        "https://a..b/",
        "https://127.0.0.1:1/a b",
        "https://127.0.0.1:1/a\r\nX: y",
        "https://127.0.0.1:1/a\0",
        "https://127.0.0.1:1/#part",
        "https://h\u{f6}st/", // lang-ignore
        &long,
    ] {
        assert_eq!(refusal(url, &[]), Some(HttpError::BadUrl), "{url:?}");
    }
}

#[test]
fn http_rejects_a_header_that_adds_another() {
    let long = "a".repeat(MAX_HEADER + 1);
    for header in [
        ("Accept", "a\r\nAuthorization: b"),
        ("Accept", "a\nb"),
        ("Accept", "a\0b"),
        ("Accept", "\u{f6}"), // lang-ignore
        ("Accept", long.as_str()),
        ("", "a"),
        ("Accept: x\r\nB", "a"),
        ("Acc ept", "a"),
    ] {
        assert_eq!(
            refusal("https://127.0.0.1:1/", &[header]),
            Some(HttpError::BadHeader),
            "{:?}",
            header.0
        );
    }
}

#[cfg(not(windows))]
#[test]
fn elsewhere_there_is_no_http() {
    assert_eq!(
        refusal("https://127.0.0.1:1/", &[]),
        Some(HttpError::Unsupported)
    );
}

#[cfg(windows)]
mod loopback {
    use std::io::{ErrorKind, Read, Write};
    use std::net::{TcpListener, TcpStream};
    use std::thread::{self, JoinHandle};
    use std::time::Duration;

    use super::{request, HANG};
    use crate::http::{get, get_loopback, ContentRange, HttpError, Request};

    fn listener() -> (TcpListener, u16) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        (listener, port)
    }

    /// Everything the client sent up to the end of its headers.
    fn head(stream: &mut TcpStream) -> String {
        let mut got = Vec::new();
        let mut byte = [0u8; 1];
        while !got.ends_with(b"\r\n\r\n") && stream.read(&mut byte).is_ok_and(|n| n == 1) {
            got.push(byte[0]);
        }
        String::from_utf8_lossy(&got).into_owned()
    }

    /// Answers one connection with `answer` and gives back what the client sent.
    fn serve(listener: TcpListener, answer: String) -> JoinHandle<String> {
        thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let got = head(&mut stream);
            let _ = stream.write_all(answer.as_bytes());
            got
        })
    }

    #[test]
    fn the_request_arrives_with_its_headers_only() {
        let (listener, port) = listener();
        let answer = "HTTP/1.1 200 OK\r\nContent-Length: 5\r\nSet-Cookie: a=b\r\nConnection: close\r\n\r\nhello";
        let server = serve(listener, answer.to_owned());
        let headers = [("Accept", "text/plain"), ("Authorization", "Bearer secret")];
        let answer = get_loopback(port, &request("https://host/a%20b?c=%2Fd&e=f", &headers));
        let answer = answer.map_err(|e| format!("{e:?}")).unwrap();
        assert_eq!((answer.status, answer.body), (200, b"hello".to_vec()));
        assert!(answer.location.is_none());
        let got = server.join().unwrap();
        assert!(
            got.starts_with("GET /a%20b?c=%2Fd&e=f HTTP/1.1\r\n"),
            "{got}"
        );
        assert!(got.contains("\r\nAccept: text/plain\r\n"), "{got}");
        assert!(
            got.contains("\r\nAuthorization: Bearer secret\r\n"),
            "{got}"
        );
        assert!(got.contains("\r\nUser-Agent: atlas-engine\r\n"), "{got}");
        for absent in ["Cookie", "Referer", "Accept-Language"] {
            assert!(!got.contains(absent), "{absent} in {got}");
        }
    }

    #[test]
    fn a_redirect_is_given_back_and_not_followed() {
        let (first, port) = listener();
        let (second, other) = listener();
        let target = format!("http://127.0.0.1:{other}/asset?sig=x");
        let answer = format!(
            "HTTP/1.1 302 Found\r\nLocation: {target}\r\nContent-Length: 4\r\nConnection: close\r\n\r\nbody"
        );
        let server = serve(first, answer);
        let headers = [("Authorization", "Bearer secret")];
        let answer = get_loopback(port, &request("https://host/", &headers));
        let answer = answer.map_err(|e| format!("{e:?}")).unwrap();
        assert_eq!(answer.status, 302);
        assert_eq!(answer.location.as_deref(), Some(target.as_str()));
        assert!(answer.body.is_empty());
        server.join().unwrap();
        second.set_nonblocking(true).unwrap();
        let nobody = second.accept().map(|_| ()).unwrap_err();
        assert_eq!(nobody.kind(), ErrorKind::WouldBlock);
    }

    #[test]
    fn a_request_to_sign_in_is_not_answered() {
        let (listener, port) = listener();
        let answer = "HTTP/1.1 401 Unauthorized\r\nWWW-Authenticate: Negotiate\r\nWWW-Authenticate: NTLM\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
        let server = serve(listener, answer.to_owned());
        let answer = get_loopback(port, &request("https://host/", &[]));
        let answer = answer.map_err(|e| format!("{e:?}")).unwrap();
        assert_eq!(answer.status, 401);
        assert!(!server.join().unwrap().contains("Authorization"));
    }

    #[test]
    fn a_server_without_tls_never_sees_a_header() {
        let (listener, port) = listener();
        let server = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut got = vec![0u8; 4096];
            let read = stream.read(&mut got).unwrap_or(0);
            let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n");
            got.truncate(read);
            got
        });
        let url = format!("https://127.0.0.1:{port}/");
        let headers = [("Authorization", "Bearer secret")];
        let error = get(&request(&url, &headers)).err();
        assert!(matches!(error, Some(HttpError::Os(_))), "{error:?}");
        let got = server.join().unwrap();
        assert!(!got.is_empty());
        assert!(!String::from_utf8_lossy(&got).contains("secret"));
    }

    #[test]
    fn an_answer_over_the_limit_is_refused() {
        // Over one read (16 KiB), so the limit counts the whole answer and not one piece.
        let limit = 20_000;
        for (size, ok) in [(limit, true), (limit + 1, false)] {
            let (listener, port) = listener();
            let body = "a".repeat(size);
            // No length is announced: the limit counts what arrives.
            let server = serve(
                listener,
                format!("HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n{body}"),
            );
            let answer = get_loopback(
                port,
                &Request {
                    limit,
                    ..request("https://host/", &[])
                },
            );
            let size_or_error = answer.map(|a| a.body.len());
            let expected = if ok {
                Ok(size)
            } else {
                Err(HttpError::TooLarge)
            };
            assert_eq!(size_or_error, expected);
            server.join().unwrap();
        }
    }

    #[test]
    fn a_location_over_the_limit_is_refused() {
        let (listener, port) = listener();
        let long = "a".repeat(crate::http::MAX_URL + 1);
        let server = serve(
            listener,
            format!("HTTP/1.1 302 Found\r\nLocation: {long}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"),
        );
        let answer = get_loopback(port, &request("https://host/", &[]));
        assert_eq!(answer.err(), Some(HttpError::TooLarge));
        server.join().unwrap();
    }

    #[test]
    fn a_server_that_drips_is_given_up() {
        let (listener, port) = listener();
        let server = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            head(&mut stream);
            let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n");
            let mut sent = 0u32;
            // Ends when the client has gone; the count only bounds one that never goes.
            while sent < 10_000 && stream.write_all(b"a").is_ok() {
                sent += 1;
                thread::sleep(Duration::from_millis(5));
            }
            sent
        });
        let answer = get_loopback(
            port,
            &Request {
                limit: usize::MAX,
                time: Duration::from_millis(300),
                ..request("https://host/", &[])
            },
        );
        assert_eq!(answer.err(), Some(HttpError::TimedOut));
        // 10 000 bytes take at least 50 s: the limit of 300 ms held on any machine.
        assert!(server.join().unwrap() < 10_000);
    }

    #[test]
    fn a_server_that_never_answers_is_given_up() {
        let (listener, port) = listener();
        let answer = get_loopback(
            port,
            &Request {
                time: Duration::from_millis(300),
                ..request("https://host/", &[])
            },
        );
        assert_eq!(answer.err(), Some(HttpError::TimedOut));
        drop(listener);
    }

    #[test]
    fn a_closed_port_is_a_coded_error() {
        let (listener, port) = listener();
        drop(listener);
        let answer = get_loopback(
            port,
            &Request {
                time: HANG,
                ..request("https://host/", &[])
            },
        );
        assert!(matches!(answer.err(), Some(HttpError::Os(code)) if code != 0));
    }

    #[test]
    fn a_part_comes_back_only_when_it_was_asked_for() {
        let reply = "HTTP/1.1 206 Partial Content\r\nContent-Range: bytes 3-6/10\r\nContent-Length: 4\r\nConnection: close\r\n\r\ndefg";
        for (range, body) in [(Some((3, 6)), "defg"), (None, "")] {
            let (listener, port) = listener();
            let server = serve(listener, reply.to_owned());
            let part_request = Request {
                range,
                ..request("https://host/", &[("Accept", "a/b")])
            };
            let answer = get_loopback(port, &part_request).map_err(|e| format!("{e:?}"));
            let answer = answer.unwrap();
            assert_eq!((answer.status, answer.body), (206, body.into()));
            let (first, last, total) = (3, 6, 10);
            let named = ContentRange { first, last, total };
            assert_eq!(answer.range, Some(named));
            let got = server.join().unwrap();
            assert_eq!(got.contains("\r\nRange: bytes=3-6\r\n"), range.is_some());
            assert_eq!(got.matches("ange:").count(), usize::from(range.is_some()));
        }
    }

    #[test]
    fn a_part_that_is_not_named_plainly_has_no_range() {
        for named in [
            "bytes 3-6/*",
            "bytes */10",
            "bytes 6-3/10",
            "bytes 3-10/10",
            "bytes +3-6/10",
            "bytes 3-6/99999999999999999999",
            "items 3-6/10",
            "3-6/10",
            "",
        ] {
            let (listener, port) = listener();
            let answer = format!(
                "HTTP/1.1 206 Partial Content\r\nContent-Range: {named}\r\nContent-Length: 4\r\nConnection: close\r\n\r\ndefg"
            );
            let server = serve(listener, answer);
            let asked = Request {
                range: Some((3, 6)),
                ..request("https://host/", &[])
            };
            let answer = get_loopback(port, &asked).map_err(|e| format!("{e:?}"));
            assert_eq!(answer.unwrap().range, None, "{named:?}");
            server.join().unwrap();
        }
    }
}
