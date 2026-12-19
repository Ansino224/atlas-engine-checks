//! Tests of fetching a payload (INS-9): pieces, resuming, and what a server may answer. The server
//! is a `Fetch` of the test's own; nothing is sent and the token is a made-up word.

use std::fs;
use std::path::PathBuf;

use crate::download::download;
use crate::fetch::authorization;
use crate::test_support::TempDir;
use crate::{
    Available, ChannelEntry, Fetch, FetchError, FetchRequest, Fetched, SignIn, Source, Token,
};

const SECRET: &str = "gho_0123456789abcdefSECRET";
const ASSET: &str = "https://api.github.com/repos/owner/repo/releases/assets/8";
const CDN: &str = "https://assets.example.invalid/payload?sig=SIGNATURE";
const PIECE: u64 = 10;

/// How the server behaves.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Server {
    Good,
    /// Answers every request with the whole file.
    Whole,
    /// Answers with the whole file once this many bytes were asked for in pieces.
    WholeAfter(u64),
    /// Says a part starts one byte later.
    WrongStart,
    /// Says the file is one byte longer.
    WrongTotal,
    /// Names no part.
    NoRange,
    /// Sends one byte less than it names.
    Short,
    /// Sends one byte more than was asked for.
    Long,
    /// Sends no byte.
    Empty,
    /// Goes away after this many bytes.
    Dies(u64),
    /// Answers with this status.
    Status(u32),
}

/// The request sent: its address, its sign-in and its range.
type Sent = (String, Option<String>, Option<(u64, u64)>);

struct Web {
    server: Server,
    bytes: Vec<u8>,
    sent: Vec<Sent>,
}

impl Web {
    fn new(server: Server, bytes: &[u8]) -> Self {
        Self {
            server,
            bytes: bytes.to_vec(),
            sent: Vec::new(),
        }
    }

    /// The ranges asked of the address without the token.
    fn ranges(&self) -> Vec<(u64, u64)> {
        let cdn = self.sent.iter().filter(|(url, ..)| url == CDN);
        cdn.filter_map(|(_, _, range)| *range).collect()
    }
}

impl Fetch for Web {
    fn get(&mut self, request: &FetchRequest<'_>) -> Result<Fetched, FetchError> {
        let header = authorization(request)?;
        self.sent
            .push((request.url.to_owned(), header, request.range));
        let mut answer = Fetched {
            status: 302,
            location: Some(CDN.to_owned()),
            range: None,
            body: Vec::new(),
        };
        if request.url == ASSET {
            return Ok(answer);
        }
        assert_eq!(request.url, CDN);
        answer.location = None;
        let total = self.bytes.len() as u64;
        let (first, last) = request.range.unwrap();
        assert!(
            first <= last && last < total,
            "{first} to {last} of {total}"
        );
        assert!(last - first < PIECE);
        assert_eq!(request.limit as u64, total, "a whole file may come back");
        let part = |first: u64, last: u64| self.bytes[first as usize..=last as usize].to_vec();
        answer.status = 206;
        answer.range = Some((first, last, total));
        answer.body = part(first, last);
        match self.server {
            Server::Good => {}
            Server::Dies(at) if first < at => {}
            Server::WholeAfter(at) if first < at => {}
            Server::Dies(_) => return Err(FetchError("the connection was lost".to_owned())),
            Server::Whole | Server::WholeAfter(_) => {
                answer.status = 200;
                answer.range = None;
                answer.body = self.bytes.clone();
            }
            Server::WrongStart => answer.range = Some((first + 1, last + 1, total)),
            Server::WrongTotal => answer.range = Some((first, last, total + 1)),
            Server::NoRange => answer.range = None,
            Server::Short => drop(answer.body.pop()),
            Server::Long => {
                answer.range = Some((first, last + 1, total));
                answer.body = part(first, last + 1);
            }
            Server::Empty => answer.body.clear(),
            Server::Status(status) => {
                answer.status = status;
                answer.body = b"SIGNATURE".to_vec();
            }
        }
        Ok(answer)
    }
}

struct Person;

impl SignIn for Person {
    fn token(&mut self) -> atlas_core::Result<Token> {
        Ok(Token::new(SECRET).unwrap())
    }
}

fn bytes() -> Vec<u8> {
    (0..35u8).map(|b| b.wrapping_mul(37)).collect()
}

fn offer(source: Source, bytes: &[u8]) -> Available {
    Available {
        source,
        entry: ChannelEntry {
            channel: "beta".to_owned(),
            version: "0.1.0-beta.2".to_owned(),
            payload: "atlas-0.1.0-beta.2.zip".to_owned(),
            size: bytes.len() as u64,
            sha256: atlas_history::sha256(bytes),
            release_sha256: [0; 32],
        },
        asset: Some(8),
    }
}

fn github() -> Available {
    offer(Source::new("github", "owner/repo").unwrap(), &bytes())
}

struct Case {
    _dir: TempDir,
    to: PathBuf,
}

impl Case {
    fn new() -> Self {
        let dir = TempDir::new("download");
        let to = dir.path().join("download.zip");
        Self { _dir: dir, to }
    }

    fn get(&self, web: &mut Web) -> Result<(), String> {
        download(&github(), &self.to, PIECE, web, &mut Person).map_err(|e| e.to_string())
    }
}

#[test]
fn a_payload_comes_in_pieces_and_the_token_stays_on_the_api() {
    let case = Case::new();
    let mut web = Web::new(Server::Good, &bytes());
    case.get(&mut web).unwrap();
    assert_eq!(fs::read(&case.to).unwrap(), bytes());
    assert_eq!(web.ranges(), [(0, 9), (10, 19), (20, 29), (30, 34)]);
    for (url, header, _) in &web.sent {
        let expected = (url == ASSET).then(|| format!("Bearer {SECRET}"));
        assert_eq!(header, &expected, "{url}");
    }
}

#[test]
fn a_lost_download_goes_on_where_it_stopped() {
    let case = Case::new();
    let error = case.get(&mut Web::new(Server::Dies(20), &bytes()));
    let error = error.unwrap_err();
    assert!(error.contains("ATL-INSTALL-0021"), "{error}");
    assert!(!error.contains("SECRET"), "{error}");
    assert_eq!(fs::read(&case.to).unwrap(), bytes()[..20]);
    let mut web = Web::new(Server::Good, &bytes());
    case.get(&mut web).unwrap();
    assert_eq!(web.ranges(), [(20, 29), (30, 34)]);
    assert_eq!(fs::read(&case.to).unwrap(), bytes());
    // What is whole is only checked.
    let mut web = Web::new(Server::Good, &bytes());
    case.get(&mut web).unwrap();
    assert!(web.sent.is_empty());
}

#[test]
fn a_whole_answer_starts_again_from_zero() {
    for (server, have) in [
        (Server::Whole, 0),
        (Server::Whole, 20),
        (Server::WholeAfter(20), 0),
    ] {
        let case = Case::new();
        fs::write(&case.to, &bytes()[..have]).unwrap();
        case.get(&mut Web::new(server, &bytes())).unwrap();
        assert_eq!(fs::read(&case.to).unwrap(), bytes(), "{server:?} {have}");
    }
    // A whole answer of another size is nothing.
    let case = Case::new();
    let mut web = Web::new(Server::Whole, &bytes());
    let mut offer = github();
    offer.entry.size -= 1;
    web.bytes.pop();
    web.bytes.pop();
    offer.entry.size = web.bytes.len() as u64;
    web.bytes.truncate(30);
    let whole = Fixed(web.bytes);
    let mut whole = whole;
    let error = download(&offer, &case.to, PIECE, &mut whole, &mut Person).unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-INSTALL-0021", "{error}");
}

/// Answers everything with the whole of some bytes.
struct Fixed(Vec<u8>);

impl Fetch for Fixed {
    fn get(&mut self, _: &FetchRequest<'_>) -> Result<Fetched, FetchError> {
        Ok(Fetched {
            status: 200,
            location: None,
            range: None,
            body: self.0.clone(),
        })
    }
}

#[test]
fn a_part_that_is_not_the_one_asked_for_is_refused() {
    for server in [
        Server::WrongStart,
        Server::WrongTotal,
        Server::NoRange,
        Server::Short,
        Server::Long,
        Server::Empty,
        Server::Status(403),
        Server::Status(416),
        Server::Status(204),
    ] {
        let case = Case::new();
        fs::write(&case.to, &bytes()[..10]).unwrap();
        let mut web = Web::new(server, &bytes());
        let error = case.get(&mut web).unwrap_err();
        assert!(error.contains("ATL-INSTALL-0021"), "{server:?}: {error}");
        assert!(!error.contains("SIGNATURE"), "{error}");
        assert_eq!(web.ranges().len(), 1, "{server:?}");
        assert_eq!(fs::read(&case.to).unwrap(), bytes()[..10], "{server:?}");
    }
}

#[test]
fn a_payload_with_another_hash_is_refused_and_removed() {
    let mut other = bytes();
    other[12] ^= 1;
    let case = Case::new();
    let error = case.get(&mut Web::new(Server::Good, &other)).unwrap_err();
    assert!(error.contains("ATL-INSTALL-0010"), "{error}");
    assert!(!case.to.exists());
    // A damaged part of an earlier run costs one new download, not the update.
    fs::write(&case.to, &other[..20]).unwrap();
    let mut web = Web::new(Server::Good, &bytes());
    case.get(&mut web).unwrap();
    assert_eq!(fs::read(&case.to).unwrap(), bytes());
    assert_eq!(web.ranges().len(), 2 + 4);
    // More than the payload is no part of it.
    fs::write(&case.to, [&bytes()[..], b"more"].concat()).unwrap();
    case.get(&mut Web::new(Server::Good, &bytes())).unwrap();
    assert_eq!(fs::read(&case.to).unwrap(), bytes());
}

#[test]
fn a_release_without_its_payload_is_refused() {
    let case = Case::new();
    let mut offer = github();
    offer.asset = None;
    let mut web = Web::new(Server::Good, &bytes());
    let error = download(&offer, &case.to, PIECE, &mut web, &mut Person).unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-INSTALL-0021");
    assert!(error.to_string().contains("atlas-0.1.0-beta.2.zip"));
    assert!(web.sent.is_empty());
}

#[test]
fn a_folder_gives_the_payload_beside_or_in_the_folder_of_its_version() {
    let place = TempDir::new("offer");
    let source = Source::new("folder", place.path().to_str().unwrap()).unwrap();
    let offer = offer(source, &bytes());
    let mut web = Web::new(Server::Good, &[]);
    let case = Case::new();
    let mut get = || download(&offer, &case.to, PIECE, &mut web, &mut Person);
    let error = get().unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-INSTALL-0021");
    let inside = place.path().join("0.1.0-beta.2");
    fs::create_dir(&inside).unwrap();
    for folder in [inside.as_path(), place.path()] {
        let file = folder.join("atlas-0.1.0-beta.2.zip");
        fs::write(&file, bytes()).unwrap();
        get().unwrap();
        assert_eq!(fs::read(&case.to).unwrap(), bytes());
        fs::remove_file(&file).unwrap();
        fs::remove_file(&case.to).unwrap();
    }
    // A shorter file than the channel names is no payload.
    fs::write(place.path().join("atlas-0.1.0-beta.2.zip"), &bytes()[..12]).unwrap();
    assert_eq!(get().unwrap_err().code().to_string(), "ATL-INSTALL-0021");
    assert!(web.sent.is_empty());
}
