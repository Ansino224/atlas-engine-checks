//! Tests of the update sources and the update check (INS-8). GitHub is a recorded exchange: a
//! `Fetch` of the test's own that answers by address and records what the real one would send
//! (its `Authorization` comes from the same `authorization` function). Nothing is sent, the real
//! `gh` is never asked, and the token is a made-up word.

use std::path::Path;

use atlas_core::fuzz::mutations;
use atlas_core::{err, Result};
use proptest::prelude::*;

use crate::errors::NOT_SIGNED_IN;
use crate::fetch::authorization;
use crate::test_support::{rel, TempDir};
use crate::{
    check_for_updates, Channel, ChannelEntry, Fetch, FetchError, FetchRequest, Fetched,
    InstalledRelease, InstalledState, SignIn, Source, Sources, Token, UpdateCheck, CHANNEL_FILE,
    INSTALLED_FILE, SOURCES_FILE,
};

const SECRET: &str = "gho_0123456789abcdefSECRET";
const LIST: &str = "https://api.github.com/repos/owner/repo/releases?per_page=30";
const ASSET: &str = "https://api.github.com/repos/owner/repo/releases/assets/7";
const CDN: &str = "https://assets.example.invalid/channel.atl?sig=SIGNATURE";

fn code<T>(result: Result<T>) -> String {
    match result {
        Ok(_) => "ok".to_owned(),
        Err(error) => error.code().to_string(),
    }
}

/// The channel file of a folder or a release that offers `version`.
fn channel(version: &str) -> String {
    Channel {
        channels: vec![ChannelEntry {
            channel: "beta".to_owned(),
            version: version.to_owned(),
            payload: format!("atlas-{}.zip", version.replace('+', "_")),
            size: 1234,
            sha256: atlas_history::sha256(b"zip"),
            release_sha256: atlas_history::sha256(b"release"),
        }],
    }
    .to_text()
    .unwrap()
}

/// An install of `versions` in a folder of the test's own, with `sources`.
fn install(versions: &[&str], sources: &[Source]) -> TempDir {
    let dir = TempDir::new("sources");
    let releases = versions.iter().map(|version| InstalledRelease {
        version: (*version).to_owned(),
        folder: rel(&format!("engines/{version}")),
        date: "2026-12-12".to_owned(),
    });
    let state = InstalledState {
        releases: releases.collect(),
        default_release: None,
        hub: "0.1.0-beta.1".to_owned(),
        sources: Vec::new(),
    };
    std::fs::create_dir(dir.path().join("config")).unwrap();
    std::fs::write(dir.path().join(INSTALLED_FILE), state.to_text().unwrap()).unwrap();
    let list = Sources {
        sources: sources.to_vec(),
        ..Sources::default()
    };
    list.write(dir.path()).unwrap();
    dir
}

/// A folder source that offers `version`, under `dir`.
fn folder(dir: &Path, name: &str, version: &str) -> Source {
    let path = dir.join(name);
    std::fs::create_dir_all(&path).unwrap();
    std::fs::write(path.join(CHANNEL_FILE), channel(version)).unwrap();
    Source::new("folder", path.to_str().unwrap()).unwrap()
}

fn github() -> Source {
    Source::new("github", "owner/repo").unwrap()
}

/// An answer: the address, the status, the redirect and the body.
type Answer = (String, u32, Option<String>, Vec<u8>);

/// A recorded exchange: an answer for each address, and what was sent.
#[derive(Default)]
struct Recorded {
    answers: Vec<Answer>,
    sent: Vec<(String, Option<String>)>,
}

impl Recorded {
    fn answer(mut self, url: &str, status: u32, body: &str) -> Self {
        let body = body.as_bytes().to_vec();
        self.answers.push((url.to_owned(), status, None, body));
        self
    }

    fn redirect(mut self, url: &str, to: &str) -> Self {
        let to = Some(to.to_owned());
        self.answers.push((url.to_owned(), 302, to, Vec::new()));
        self
    }
}

impl Fetch for Recorded {
    fn get(&mut self, request: &FetchRequest<'_>) -> std::result::Result<Fetched, FetchError> {
        let header = authorization(request)?;
        self.sent.push((request.url.to_owned(), header));
        let found = self.answers.iter().find(|(url, ..)| url == request.url);
        let (_, status, location, body) =
            found.ok_or_else(|| FetchError("there is no such host".to_owned()))?;
        if body.len() > request.limit {
            return Err(FetchError("the answer is too large".to_owned()));
        }
        Ok(Fetched {
            status: *status,
            location: location.clone(),
            range: None,
            body: body.clone(),
        })
    }
}

/// A person signed in, or not.
struct Person {
    signed_in: bool,
    asked: usize,
}

impl Person {
    fn new() -> Self {
        Self {
            signed_in: true,
            asked: 0,
        }
    }
}

impl SignIn for Person {
    fn token(&mut self) -> Result<Token> {
        self.asked += 1;
        if self.signed_in {
            Ok(Token::new(SECRET).unwrap())
        } else {
            Err(err!(NOT_SIGNED_IN, reason = "`gh` is not installed"))
        }
    }
}

fn release(tag: &str, id: u64) -> String {
    format!(
        r#"{{"tag_name":"{tag}","draft":false,"prerelease":true,"body":"text","assets":[
            {{"name":"atlas.zip","id":99}},{{"name":"channel.atl","id":{id}}}]}}"#
    )
}

fn list(releases: &[String]) -> String {
    format!("[{}]", releases.join(","))
}

/// GitHub as it answers: the list, the asset's redirect, the file.
fn github_with(version: &str) -> Recorded {
    Recorded::default()
        .answer(LIST, 200, &list(&[release(&format!("v{version}"), 7)]))
        .redirect(ASSET, CDN)
        .answer(CDN, 200, &channel(version))
}

fn check(dir: &TempDir, web: &mut Recorded) -> UpdateCheck {
    check_for_updates(dir.path(), web, &mut Person::new()).unwrap()
}

fn offered(found: &UpdateCheck) -> Option<&str> {
    found.offered.as_ref().map(|o| o.entry.version.as_str())
}

#[test]
fn folder_source_sees_a_newer_prerelease() {
    let place = TempDir::new("offer");
    let source = folder(place.path(), "beta", "0.1.0-beta.2");
    let dir = install(&["0.1.0-beta.1"], std::slice::from_ref(&source));
    let mut web = Recorded::default();
    let found = check(&dir, &mut web);
    assert_eq!(found.installed, "0.1.0-beta.1");
    let update = found.update().unwrap();
    assert_eq!(update.entry.version, "0.1.0-beta.2");
    assert_eq!(update.entry.size, 1234);
    assert_eq!(update.source, source);
    assert!(found.failed.is_empty());
    assert!(
        web.sent.is_empty(),
        "a folder source asks nothing of the web"
    );
}

#[test]
fn the_same_or_an_older_release_is_no_update() {
    let place = TempDir::new("offer");
    for (number, (versions, offer, update)) in [
        (&["0.1.0-beta.2"][..], "0.1.0-beta.2", false),
        (&["0.1.0-beta.3", "0.1.0-beta.2"][..], "0.1.0-beta.2", false),
        (&["0.1.0-beta.9", "0.1.0-beta.2"][..], "0.1.0-beta.10", true),
        (&["0.1.0"][..], "0.1.0-beta.9", false),
        (&["0.1.0-beta.1+a"][..], "0.1.0-beta.1+b", false),
        (&[][..], "0.1.0-beta.1", true),
    ]
    .into_iter()
    .enumerate()
    {
        let source = folder(place.path(), &number.to_string(), offer);
        let dir = install(versions, &[source]);
        let found = check(&dir, &mut Recorded::default());
        assert_eq!(offered(&found), Some(offer));
        assert_eq!(found.update().is_some(), update, "{versions:?} {offer}");
    }
}

#[test]
fn prerelease_order_follows_semver() {
    // The order of SemVer 2.0.0 section 11, each newer than the one before it.
    let order = [
        "0.9.9",
        "1.0.0-alpha",
        "1.0.0-alpha.1",
        "1.0.0-alpha.beta",
        "1.0.0-beta",
        "1.0.0-beta.2",
        "1.0.0-beta.11",
        "1.0.0-rc.1",
        "1.0.0",
        "1.0.1-beta.1",
        "1.10.0",
        "2.0.0",
    ];
    let place = TempDir::new("order");
    for pair in order.windows(2) {
        for (installed, offer, update) in [(pair[0], pair[1], true), (pair[1], pair[0], false)] {
            let dir = install(&[installed], &[folder(place.path(), "beta", offer)]);
            let found = check(&dir, &mut Recorded::default());
            assert_eq!(offered(&found), Some(offer));
            assert_eq!(found.update().is_some(), update, "{installed} to {offer}");
        }
    }
}

#[test]
fn a_version_that_is_not_semver_is_refused() {
    let place = TempDir::new("version");
    for version in [
        "zzz",
        "1",
        "1.0",
        "1.0.0.0",
        "01.0.0",
        "1.0.0-",
        "1.0.0-a..b",
        "1.0.0-01",
        "1.0.0+",
        "1.0.0-a+b+c",
    ] {
        let dir = install(&["0.1.0"], &[folder(place.path(), "beta", version)]);
        let found = check(&dir, &mut Recorded::default());
        assert!(found.offered.is_none(), "{version}");
        assert_eq!(found.failed.len(), 1, "{version}");
    }
}

#[test]
fn token_never_crosses_a_redirect() {
    let dir = install(&["0.1.0-beta.1"], &[github()]);
    let mut web = github_with("0.1.0-beta.2");
    let mut person = Person::new();
    let found = check_for_updates(dir.path(), &mut web, &mut person).unwrap();
    assert_eq!(found.update().unwrap().entry.version, "0.1.0-beta.2");
    let bearer = Some(format!("Bearer {SECRET}"));
    assert_eq!(
        web.sent,
        [
            (LIST.to_owned(), bearer.clone()),
            (ASSET.to_owned(), bearer),
            (CDN.to_owned(), None),
        ]
    );
    assert_eq!(person.asked, 1);
}

#[test]
fn a_redirect_back_to_the_api_still_has_no_token() {
    let dir = install(&["0.1.0-beta.1"], &[github()]);
    let back = "https://api.github.com/back";
    let mut web = Recorded::default()
        .answer(LIST, 200, &list(&[release("v0.1.0-beta.2", 7)]))
        .redirect(ASSET, CDN)
        .redirect(CDN, back)
        .answer(back, 200, &channel("0.1.0-beta.2"));
    let found = check(&dir, &mut web);
    assert_eq!(offered(&found), Some("0.1.0-beta.2"));
    assert_eq!(
        web.sent[2..],
        [(CDN.to_owned(), None), (back.to_owned(), None)]
    );
}

#[test]
fn a_bad_redirect_is_refused() {
    let dir = install(&["0.1.0-beta.1"], &[github()]);
    let offer = || Recorded::default().answer(LIST, 200, &list(&[release("v0.1.0-beta.2", 7)]));
    for target in [
        "http://assets.example.invalid/SIGNATURE",
        "//x/",
        "/x",
        "file:///x",
        "",
    ] {
        let mut web = offer().redirect(ASSET, target);
        let found = check(&dir, &mut web);
        assert!(found.offered.is_none(), "{target}");
        assert_eq!(web.sent.len(), 2, "{target} was asked");
        assert!(!found.failed[0].to_string().contains("SIGNATURE"));
    }
    // A loop ends: the list, the asset, then three more addresses.
    let mut web = offer().redirect(ASSET, CDN).redirect(CDN, CDN);
    assert!(check(&dir, &mut web).offered.is_none());
    assert_eq!(web.sent.len(), 5);
    // The list itself never moves: a token would be needed on the next address.
    let mut web = Recorded::default().redirect(LIST, "https://api.github.com/repositories/1");
    let found = check(&dir, &mut web);
    assert_eq!(web.sent.len(), 1);
    assert!(found.failed[0].to_string().contains("moved"));
}

#[test]
fn token_is_never_written() {
    let place = TempDir::new("offer");
    let last = folder(place.path(), "beta", "0.1.0-beta.2");
    let dir = install(&["0.1.0-beta.1"], &[github(), last]);
    let mut texts = Vec::new();
    for mut web in [
        github_with("0.1.0-beta.2"),
        Recorded::default(),
        Recorded::default().answer(LIST, 401, SECRET),
        Recorded::default().answer(LIST, 200, SECRET),
        Recorded::default().answer(LIST, 200, &list(&[release(SECRET, 7)])),
        Recorded::default()
            .answer(LIST, 200, &list(&[release("v0.1.0-beta.2", 7)]))
            .redirect(ASSET, &format!("http://x.invalid/{SECRET}")),
        Recorded::default()
            .answer(LIST, 200, &list(&[release("v0.1.0-beta.2", 7)]))
            .redirect(ASSET, CDN)
            .answer(CDN, 200, SECRET),
    ] {
        let found = check(&dir, &mut web);
        assert!(found.offered.is_some());
        texts.push(format!("{found:?}"));
        texts.extend(found.failed.iter().map(ToString::to_string));
        assert!(web.sent.iter().any(|(_, header)| header.is_some()));
        assert!(web.sent.iter().all(|(url, _)| !url.contains("SECRET")));
    }
    for root in [dir.path(), place.path()] {
        let mut folders = vec![root.to_path_buf()];
        while let Some(folder) = folders.pop() {
            for entry in std::fs::read_dir(folder).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    folders.push(path);
                } else {
                    let bytes = std::fs::read(&path).unwrap();
                    texts.push(String::from_utf8_lossy(&bytes).into_owned());
                }
            }
        }
    }
    assert!(texts.len() > 10);
    for text in texts {
        assert!(!text.contains("SECRET"), "{text}");
    }
}

#[test]
fn failing_source_falls_to_the_next() {
    let place = TempDir::new("offer");
    let missing = place.path().join("missing");
    let missing = Source::new("folder", missing.to_str().unwrap()).unwrap();
    let damaged = folder(place.path(), "damaged", "0.1.0-beta.9");
    std::fs::write(place.path().join("damaged").join(CHANNEL_FILE), "x").unwrap();
    let last = folder(place.path(), "beta", "0.1.0-beta.2");
    let never = folder(place.path(), "never", "0.1.0-beta.3");
    let sources = [github(), missing, damaged, last.clone(), never];
    let dir = install(&["0.1.0-beta.1"], &sources);
    let mut signed_out = Person {
        signed_in: false,
        ..Person::new()
    };
    let mut web = Recorded::default();
    let found = check_for_updates(dir.path(), &mut web, &mut signed_out).unwrap();
    assert_eq!(found.update().unwrap().source, last);
    assert!(web.sent.is_empty(), "nothing is sent without a token");
    let failed: Vec<String> = found.failed.iter().map(ToString::to_string).collect();
    assert_eq!(failed.len(), 3, "{failed:?}");
    for (text, source) in failed.iter().zip(&sources) {
        assert!(text.contains(&source.to_string()), "{text}");
    }
    assert!(failed[0].contains("gh auth login"), "{failed:?}");
    assert!(failed[1].contains(CHANNEL_FILE), "{failed:?}");
}

#[test]
fn no_answer_offers_nothing() {
    let dir = install(&["0.1.0-beta.1"], &[github()]);
    for (status, word) in [
        (401, "gh auth login"),
        (403, "refuses"),
        (429, "refuses"),
        (404, "not found"),
        (500, "500"),
    ] {
        let mut web = Recorded::default().answer(LIST, status, "");
        let found = check(&dir, &mut web);
        assert!(found.offered.is_none() && found.update().is_none());
        let text = found.failed[0].to_string();
        assert!(text.contains(word), "{status}: {text}");
    }
}

#[test]
fn github_gives_the_newest_release_whatever_its_order() {
    let dir = install(&["0.1.0-beta.1"], &[github()]);
    let draft = release("v0.1.0-beta.30", 30).replace("\"draft\":false", "\"draft\":true");
    let bare = r#"{"tag_name":"v0.1.0-beta.40","draft":false,"assets":[]}"#.to_owned();
    let releases = [
        release("v0.1.0-beta.9", 9),
        release("nightly", 1),
        release("v0.1.0-beta.10", 7),
        release("v../../x", 2),
        draft,
        bare,
        release("v0.1.0-beta.2", 2),
    ];
    let mut web = Recorded::default()
        .answer(LIST, 200, &list(&releases))
        .answer(ASSET, 200, &channel("0.1.0-beta.10"));
    let found = check(&dir, &mut web);
    assert_eq!(offered(&found), Some("0.1.0-beta.10"), "{found:?}");
    assert_eq!(web.sent.len(), 2);
}

#[test]
fn a_release_that_says_another_version_is_refused() {
    let dir = install(&["0.1.0-beta.1"], &[github()]);
    let mut web = Recorded::default()
        .answer(LIST, 200, &list(&[release("v0.1.0-beta.2", 7)]))
        .answer(ASSET, 200, &channel("0.1.0-beta.99"));
    let found = check(&dir, &mut web);
    assert!(found.offered.is_none());
    assert!(found.failed[0].to_string().contains("another version"));
}

#[test]
fn hostile_answers_are_refused() {
    let place = TempDir::new("hostile");
    let source = folder(place.path(), "beta", "0.1.0-beta.2");
    let file = place.path().join("beta").join(CHANNEL_FILE);
    let good = channel("0.1.0-beta.2");
    let dir = install(&["0.1.0-beta.1"], &[source]);
    for text in [
        String::new(),
        good.replace("atlas-0.1.0-beta.2.zip", "../x.zip"),
        good.replace("\"beta\"", "\"stable\""),
        good.replace("size: 1234", "size: 0"),
        good.replace("size: 1234", "size: 4294967296"),
        good.replace("size: 1234", "size: -1"),
        format!("{good}//{}", "a".repeat(70_000)),
    ] {
        assert_ne!(text, good);
        std::fs::write(&file, &text).unwrap();
        let found = check(&dir, &mut Recorded::default());
        assert!(found.offered.is_none(), "{}", &text[..text.len().min(200)]);
        assert_eq!(found.failed.len(), 1);
    }
    let github = install(&["0.1.0-beta.1"], &[github()]);
    for body in ["", "{}", "[1]", "[", r#"[{"tag_name":7}]"#, "[]"] {
        let mut web = Recorded::default().answer(LIST, 200, body);
        let found = check(&github, &mut web);
        assert!(found.offered.is_none() && found.failed.len() == 1, "{body}");
        assert_eq!(web.sent.len(), 1, "{body}");
    }
    let listed = list(&[release("v0.1.0-beta.2", 7)]);
    for changed in mutations(listed.as_bytes(), 500) {
        let text = String::from_utf8_lossy(&changed).into_owned();
        let mut web = Recorded::default().answer(LIST, 200, &text);
        let found = check(&github, &mut web);
        assert!(found.offered.is_none(), "the file itself is never there");
        for (url, _) in &web.sent[1..] {
            let id = url.strip_prefix(&ASSET[..ASSET.len() - 1]).unwrap();
            assert!(id.bytes().all(|b| b.is_ascii_digit()), "{url}");
        }
    }
}

#[test]
fn sources_round_trip_in_order() {
    let place = TempDir::new("place");
    let folder = Source::new("folder", place.path().to_str().unwrap()).unwrap();
    let dir = install(&["0.1.0-beta.1"], &[github(), folder.clone()]);
    let mut list = Sources::read(dir.path()).unwrap();
    assert_eq!(list.channel, "beta");
    assert_eq!(list.sources, [github(), folder.clone()]);
    assert_eq!(code(list.add(github())), "ATL-INSTALL-0018");
    assert_eq!(code(list.remove(0)), "ATL-INSTALL-0018");
    assert_eq!(code(list.remove(3)), "ATL-INSTALL-0018");
    assert_eq!(list.remove(1).unwrap(), github());
    assert_eq!(list.sources, [folder]);
    list.write(dir.path()).unwrap();
    assert_eq!(Sources::read(dir.path()).unwrap(), list);
    while list.sources.len() < 16 {
        let name = format!("owner/repo{}", list.sources.len());
        list.add(Source::new("github", &name).unwrap()).unwrap();
    }
    assert_eq!(code(list.add(github())), "ATL-INSTALL-0018");
}

/// The v1 fixture, with its full path written as this system writes one.
fn fixture() -> String {
    let text = include_str!("../tests/fixtures/formats/sources/v1/sources.atl");
    if cfg!(windows) {
        text.to_owned()
    } else {
        text.replace("C:/", "/")
    }
}

#[test]
fn old_sources_fixtures_load() {
    let text = fixture();
    let sources = Sources::parse(SOURCES_FILE, &text).unwrap();
    assert_eq!(sources.channel, "beta");
    assert_eq!(sources.sources.len(), 2);
    assert_eq!(
        sources.sources[0],
        Source::Github("Owner-1/repo.name_2".to_owned())
    );
    assert!(matches!(&sources.sources[1], Source::Folder(p) if p.ends_with("/atlas/beta")));
    assert_eq!(sources.to_text().unwrap(), text.replace("\r\n", "\n"));
    for bad in [
        text.replace("\"github\"", "\"web\""),
        text.replace("Owner-1/repo.name_2", "../.."),
        text.replace("\"beta\"", "\"../x\""),
        text.replace("place:", "url:"),
        text.replace("sources 1", "sources 2"),
    ] {
        assert_ne!(bad, text);
        assert!(Sources::parse(SOURCES_FILE, &bad).is_err(), "{bad}");
    }
}

#[test]
fn a_bad_source_is_refused() {
    for place in [
        "",
        "owner",
        "owner/",
        "/repo",
        "owner/repo/x",
        "owner/..",
        "owner/.",
        "own er/repo",
        "owner/repo?x",
        "owner/re#po",
        "../repo",
        "own.er/repo",
        "owner/re%2Fpo",
        "owner\\repo",
        "https://github.com/owner/repo",
    ] {
        assert_eq!(
            code(Source::new("github", place)),
            "ATL-INSTALL-0018",
            "{place}"
        );
    }
    let long = format!("o/{}", "a".repeat(101));
    assert_eq!(code(Source::new("github", &long)), "ATL-INSTALL-0018");
    for place in ["", "relative", "./x", "a\nb"] {
        assert_eq!(
            code(Source::new("folder", place)),
            "ATL-INSTALL-0018",
            "{place:?}"
        );
    }
    assert_eq!(code(Source::new("web", "owner/repo")), "ATL-INSTALL-0018");
}

#[test]
fn nothing_is_asked_without_an_install_or_a_source() {
    let empty = TempDir::new("empty");
    let mut web = Recorded::default();
    let mut person = Person::new();
    let found = check_for_updates(empty.path(), &mut web, &mut person);
    assert_eq!(code(found), "ATL-INSTALL-0017");
    assert_eq!(code(Sources::read(empty.path())), "ATL-INSTALL-0017");
    assert_eq!(
        code(Sources::default().write(empty.path())),
        "ATL-INSTALL-0017"
    );
    assert_eq!(std::fs::read_dir(empty.path()).unwrap().count(), 0);
    let dir = install(&["0.1.0-beta.1"], &[]);
    let found = check_for_updates(dir.path(), &mut web, &mut person);
    assert_eq!(code(found), "ATL-INSTALL-0020");
    assert!(web.sent.is_empty());
    assert_eq!(person.asked, 0);
}

#[test]
fn mutated_sources_never_panic() {
    for changed in mutations(fixture().as_bytes(), 256) {
        if let Ok(changed) = String::from_utf8(changed) {
            let _ = Sources::parse(SOURCES_FILE, &changed);
        }
    }
}

proptest! {
    #[test]
    fn random_sources_never_panic(text in ".{0,200}") {
        let _ = Sources::parse(SOURCES_FILE, &format!("//! atlas sources 1\n{text}"));
        let _ = Source::new("github", &text);
        let _ = Source::new("folder", &text);
    }
}
