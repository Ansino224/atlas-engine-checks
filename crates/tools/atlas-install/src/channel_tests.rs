//! Tests of `channel.atl` (INS-6): what the release step writes beside the payload, read back
//! the same; a payload name that is not a plain zip name and a channel named twice are refused;
//! hostile text never panics.

use atlas_core::fuzz::mutations;
use proptest::prelude::*;

use crate::{Channel, ChannelEntry, CHANNEL_FILE};

fn code<T>(result: atlas_core::Result<T>) -> String {
    match result {
        Ok(_) => "ok".to_owned(),
        Err(error) => error.code().to_string(),
    }
}

fn entry() -> ChannelEntry {
    ChannelEntry {
        channel: "beta".to_owned(),
        version: "0.1.0-beta.2".to_owned(),
        payload: "atlas-0.1.0-beta.2.zip".to_owned(),
        size: 1234,
        sha256: atlas_history::sha256(b"zip"),
        release_sha256: atlas_history::sha256(b"release"),
    }
}

#[test]
fn channel_round_trips() {
    let channel = Channel {
        channels: vec![entry()],
    };
    let text = channel.to_text().unwrap();
    assert!(text.starts_with("//! atlas channel 1"), "{text}");
    assert_eq!(Channel::parse(CHANNEL_FILE, &text).unwrap(), channel);
}

#[test]
fn old_channel_fixtures_load() {
    let text = include_str!("../tests/fixtures/formats/channel/v1/channel.atl");
    let channel = Channel::parse(CHANNEL_FILE, text).unwrap();
    assert_eq!(channel.channels.len(), 1);
    let beta = &channel.channels[0];
    assert_eq!(beta.channel, "beta");
    assert_eq!(beta.version, "0.1.0-beta.1");
    assert_eq!(beta.payload, "atlas-0.1.0-beta.1.zip");
    assert_eq!(beta.size, 3);
    assert_eq!(beta.sha256, atlas_history::sha256(b"zip"));
    assert_eq!(beta.release_sha256, atlas_history::sha256(b"release"));
    assert_eq!(channel.newest("beta"), Some(beta));
    assert_eq!(channel.newest("stable"), None);
}

#[test]
fn payload_name_must_be_a_plain_zip_name() {
    for name in [
        "",
        "../atlas.zip",
        "beta/atlas.zip",
        r"beta\atlas.zip",
        "C:atlas.zip",
        "atlas.exe",
        ".zip",
    ] {
        let channel = Channel {
            channels: vec![ChannelEntry {
                payload: name.to_owned(),
                ..entry()
            }],
        };
        assert_eq!(code(channel.to_text()), "ATL-INSTALL-0001", "{name:?}");
    }
}

#[test]
fn a_channel_named_twice_is_refused() {
    let channel = Channel {
        channels: vec![entry(), entry()],
    };
    assert_eq!(code(channel.to_text()), "ATL-INSTALL-0001");
    let bad_version = Channel {
        channels: vec![ChannelEntry {
            version: "not a version".to_owned(),
            ..entry()
        }],
    };
    assert_eq!(code(bad_version.to_text()), "ATL-INSTALL-0001");
}

#[test]
fn mutated_channel_text_never_panics() {
    let text = Channel {
        channels: vec![entry()],
    }
    .to_text()
    .unwrap();
    for mutated in mutations(text.as_bytes(), 256) {
        if let Ok(mutated) = String::from_utf8(mutated) {
            let _ = Channel::parse(CHANNEL_FILE, &mutated);
        }
    }
}

proptest! {
    #[test]
    fn random_channel_text_never_panics(text in ".{0,200}") {
        let _ = Channel::parse(CHANNEL_FILE, &text);
        let _ = Channel::parse(CHANNEL_FILE, &format!("//! atlas channel 1\n{text}"));
    }
}
