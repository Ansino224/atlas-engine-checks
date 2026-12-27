use super::*;

/// The two seals of one handshake, and the key the client met.
fn pair(seed: u64) -> (Box<dyn Seal>, Box<dyn Seal>, PublicKey) {
    let mut random = Random::fixed(seed);
    let key = ServerKey::from_bytes([7; KEY]);
    let (mut asked, first) = Asked::new(&mut random).unwrap();
    let (second, server) = answer(&key, &mut random, &first, [1, 2, 3, 4]).unwrap();
    assert_eq!(asked.read(&second).unwrap(), [1, 2, 3, 4]);
    let (met, client) = asked.finish().unwrap();
    (client, server, met)
}

fn sealed(seal: &dyn Seal, number: u64, plain: &[u8]) -> Vec<u8> {
    let mut bytes = Vec::new();
    seal.seal(number, b"head", plain, &mut bytes).unwrap();
    bytes
}

fn opened(seal: &dyn Seal, number: u64, bytes: &[u8]) -> Option<Vec<u8>> {
    let mut plain = Vec::new();
    seal.open(number, b"head", bytes, &mut plain).ok()?;
    Some(plain)
}

#[test]
fn both_ends_open_what_the_other_sealed() {
    let (client, server, met) = pair(1);
    let key = ServerKey::from_bytes([7; KEY]);
    assert_eq!(met, key.public_key().unwrap());
    for (from, to) in [(&client, &server), (&server, &client)] {
        for plain in [&b""[..], b"a message", &[9; 1_171]] {
            let bytes = sealed(&**from, 5, plain);
            assert_eq!(bytes.len(), plain.len() + SEAL);
            assert_eq!(opened(&**to, 5, &bytes).as_deref(), Some(plain));
            assert!(plain.is_empty() || !bytes.windows(plain.len()).any(|part| part == plain));
        }
    }
}

#[test]
fn one_changed_bit_is_refused() {
    let (client, server, _) = pair(2);
    let bytes = sealed(&*client, 1, b"a message");
    for bit in 0..bytes.len() * 8 {
        let mut changed = bytes.clone();
        changed[bit / 8] ^= 1 << (bit % 8);
        assert!(opened(&*server, 1, &changed).is_none(), "bit {bit}");
    }
    let mut plain = Vec::new();
    assert!(server.open(1, b"Head", &bytes, &mut plain).is_err());
    assert!(server.open(2, b"head", &bytes, &mut plain).is_err());
    assert!(plain.is_empty(), "nothing of a refused one is handed over");
}

#[test]
fn another_session_does_not_open_it() {
    let (client, _, _) = pair(3);
    let (other_client, other_server, _) = pair(4);
    let bytes = sealed(&*client, 1, b"a message");
    assert!(opened(&*other_server, 1, &bytes).is_none());
    assert!(opened(&*other_client, 1, &bytes).is_none());
    assert!(opened(&*client, 1, &bytes).is_none(), "nor who sealed it");
}

#[test]
fn a_changed_handshake_is_refused_and_the_good_one_still_works() {
    let mut random = Random::fixed(5);
    let key = ServerKey::from_bytes([7; KEY]);
    let (mut asked, first) = Asked::new(&mut random).unwrap();
    let (second, _) = answer(&key, &mut random, &first, [0; 4]).unwrap();
    for bit in 0..second.len() * 8 {
        let mut changed = second;
        changed[bit / 8] ^= 1 << (bit % 8);
        // The highest bit of a point is not part of it, but it is part of what the seal covers.
        assert!(asked.read(&changed).is_err(), "bit {bit}");
    }
    assert!(asked.read(&second).is_ok());
}

#[test]
fn an_answer_is_bound_to_who_asked_and_when() {
    let cookies = Cookies::new(&mut Random::fixed(6)).unwrap();
    let at = |text: &str| Address::new(text.parse().unwrap());
    let from = at("192.0.2.7:4000");
    let nonce = [3; NONCE];
    let cookie = cookies.make(from, nonce, 10).unwrap();
    let holds = |from, nonce, second| cookies.holds(from, nonce, second, cookie);
    assert!((10..=12).all(|second| holds(from, nonce, second)));
    assert!(!holds(from, nonce, 13) && !holds(from, nonce, 9));
    assert!(!holds(at("192.0.2.7:4001"), nonce, 10));
    assert!(!holds(at("192.0.2.8:4000"), nonce, 10));
    assert!(!holds(from, [4; NONCE], 10));
    for byte in 0..COOKIE {
        let mut changed = cookie;
        changed[byte] ^= 1;
        assert!(!cookies.holds(from, nonce, 10, changed), "byte {byte}");
    }
    let others = Cookies::new(&mut Random::fixed(7)).unwrap();
    assert!(!others.holds(from, nonce, 10, cookie));
}

#[test]
fn the_random_bytes_of_the_system_differ() {
    let [mut a, mut b] = [[0; 32]; 2];
    Random::System.fill(&mut a).unwrap();
    Random::System.fill(&mut b).unwrap();
    assert_ne!(a, b);
    let [one, two] = [ServerKey::new().unwrap(), ServerKey::new().unwrap()];
    assert_ne!(one.public_key().unwrap(), two.public_key().unwrap());
}

/// The key agreement of RFC 7748, section 6.1: the public key of a known private one.
#[test]
fn a_public_key_is_the_one_of_the_standard() {
    let hex = |text: &str| -> [u8; KEY] {
        std::array::from_fn(|i| u8::from_str_radix(&text[2 * i..2 * i + 2], 16).unwrap())
    };
    let key = ServerKey::from_bytes(hex(
        "77076d0a7318a57d3c16c17251b26645df4c2f87ebc0992ab177fba51db92c2a",
    ));
    let public = hex("8520f0098930a754748b7ddcb43ef75a0dbf3a0d26381af4eba4a98eaa9b4e6a");
    assert_eq!(key.public_key().unwrap().bytes(), public);
}

#[test]
fn no_text_holds_a_key() {
    let key = ServerKey::from_bytes([0xAB; KEY]);
    let public = PublicKey::new([0xCD; KEY]);
    assert_eq!(format!("{key:?} {public:?}"), "ServerKey(..) PublicKey(..)");
}
