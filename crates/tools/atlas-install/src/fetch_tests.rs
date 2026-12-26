//! Tests of reading an update source (INS-8). The real `gh` is never asked for a token and
//! nothing leaves this machine.

use crate::fetch::authorization;
use crate::test_support::TempDir;
use crate::{Fetch, FetchRequest, FolderFetch, GhCli, SignIn, Token};

const SECRET: &str = "gho_0123456789abcdefSECRET";

fn request<'a>(url: &'a str, token: Option<&'a Token>) -> FetchRequest<'a> {
    FetchRequest {
        url,
        token,
        accept: "*/*",
        range: None,
        limit: 8,
    }
}

#[test]
fn missing_gh_names_the_fix() {
    let mut gh = GhCli::named("atlas-test-no-such-program");
    let error = gh.token().unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-INSTALL-0019");
    let text = error.to_string();
    assert!(text.contains("not signed in to GitHub"), "{text}");
    assert!(text.contains("not installed"), "{text}");
    assert!(text.contains("gh auth login"), "{text}");
}

#[cfg(windows)]
#[test]
fn a_gh_that_is_logged_out_names_the_fix() {
    // `find.exe` refuses the words `auth token` and ends with an error, as a logged-out `gh`.
    let error = GhCli::named("find.exe").token().unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-INSTALL-0019");
    let text = error.to_string();
    assert!(text.contains("logged out"), "{text}");
    assert!(text.contains("gh auth login"), "{text}");
}

#[test]
fn a_token_takes_one_printable_word() {
    for good in [SECRET, "gho_a\n", "gho_a\r\n"] {
        assert!(Token::new(good).is_some(), "{good:?}");
    }
    let long = "a".repeat(4097);
    for bad in [
        "",
        "\n",
        "gho a",
        "gho\r\nX-Other: 1",
        "gho\0",
        "gho\u{f6}", // lang-ignore
        long.as_str(),
    ] {
        assert!(Token::new(bad).is_none(), "{bad:?}");
    }
}

#[test]
fn a_token_is_never_printed() {
    let token = Token::new(SECRET).unwrap();
    let request = request("https://api.github.com/x", Some(&token));
    for text in [format!("{token:?}"), format!("{request:?}")] {
        assert!(!text.contains("SECRET"), "{text}");
        assert!(text.contains("hidden"), "{text}");
    }
}

#[test]
fn the_token_goes_to_the_api_host_only() {
    let token = Token::new(SECRET).unwrap();
    let header = authorization(&request("https://api.github.com/repos/a/b", Some(&token)));
    assert_eq!(header.unwrap(), Some(format!("Bearer {SECRET}")));
    for url in [
        "http://api.github.com/repos",
        "https://api.github.com",
        "https://api.github.com:444/repos",
        "https://api.github.com.example.invalid/",
        "https://api.github.com@example.invalid/",
        "https://example.invalid/https://api.github.com/",
        "https://github.com/",
        "HTTPS://API.GITHUB.COM/",
        "",
    ] {
        let error = authorization(&request(url, Some(&token))).unwrap_err();
        assert!(!error.0.contains("SECRET"), "{error:?}");
        assert_eq!(authorization(&request(url, None)), Ok(None), "{url}");
    }
}

#[cfg(feature = "system")]
#[test]
fn the_web_refuses_a_token_for_another_host_before_it_connects() {
    let token = Token::new(SECRET).unwrap();
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("https://{}/", listener.local_addr().unwrap());
    let error = crate::WebFetch
        .get(&request(&url, Some(&token)))
        .err()
        .unwrap();
    assert!(
        error.0.contains("only to") && !error.0.contains("SECRET"),
        "{error:?}"
    );
    listener.set_nonblocking(true).unwrap();
    assert!(listener.accept().is_err());
    let plain = crate::WebFetch
        .get(&request("http://127.0.0.1:1/", None))
        .err()
        .unwrap();
    assert!(plain.0.contains("https"), "{plain:?}");
}

#[test]
fn a_folder_gives_its_files_up_to_the_limit() {
    let dir = TempDir::new("folder-fetch");
    std::fs::write(dir.path().join("eight"), b"12345678").unwrap();
    std::fs::write(dir.path().join("nine"), b"123456789").unwrap();
    let mut folder = FolderFetch {
        folder: dir.path().to_path_buf(),
    };
    let eight = folder.get(&request("eight", None)).ok().unwrap();
    assert_eq!((eight.status, eight.body), (200, b"12345678".to_vec()));
    assert!(folder.get(&request("nine", None)).is_err());
    let absent = folder.get(&request("absent", None)).ok().unwrap();
    assert_eq!((absent.status, absent.body.len()), (404, 0));
    for outside in ["../x", "a/b", r"a\b", "C:x", "", ".."] {
        assert!(folder.get(&request(outside, None)).is_err(), "{outside}");
    }
}

#[test]
fn a_folder_gives_the_part_asked_for() {
    let dir = TempDir::new("folder-part");
    std::fs::write(dir.path().join("ten"), b"0123456789").unwrap();
    let mut folder = FolderFetch {
        folder: dir.path().to_path_buf(),
    };
    let mut part = |first, last| {
        let request = FetchRequest {
            range: Some((first, last)),
            ..request("ten", None)
        };
        let answer = folder.get(&request).ok().unwrap();
        (answer.status, answer.range, answer.body)
    };
    assert_eq!(part(3, 6), (206, Some((3, 6, 10)), b"3456".to_vec()));
    assert_eq!(part(8, 9), (206, Some((8, 9, 10)), b"89".to_vec()));
    // Past the end it gives what is there, and says the true size.
    assert_eq!(part(8, 12), (206, Some((8, 12, 10)), b"89".to_vec()));
    assert_eq!(part(12, 14), (206, Some((12, 14, 10)), Vec::new()));
}
