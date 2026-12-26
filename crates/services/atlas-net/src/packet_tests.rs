use proptest::prelude::*;

use crate::connection::{INPUT_LIMIT, INPUT_TICKS, LOOSE_LIMIT};
use crate::errors;
use crate::packet::{Acknowledged, Input, Packet, Part, Piece, HEAD, ROOM, SEAL};
use crate::reliable::PIECE;
use crate::MAX_DATAGRAM;

fn write(packet: &Packet<'_>) -> Vec<u8> {
    let mut bytes = Vec::new();
    Packet::write_head(
        &mut bytes,
        packet.connection,
        packet.number,
        packet.acknowledged,
    );
    assert_eq!(bytes.len(), HEAD);
    for part in &packet.parts {
        let before = bytes.len();
        part.write(&mut bytes);
        assert_eq!(bytes.len() - before, part.size());
    }
    bytes
}

fn packet(parts: Vec<Part<'_>>) -> Packet<'_> {
    Packet {
        connection: 7,
        number: 40,
        acknowledged: Acknowledged {
            newest: 3,
            mask: 0b10,
        },
        parts,
    }
}

/// The reason a datagram is refused with; the code is always the same.
fn refused(bytes: &[u8]) -> String {
    let error = Packet::read(bytes).unwrap_err();
    assert_eq!(error.code(), errors::DATAGRAM_DAMAGED.code);
    error.to_string()
}

fn with_parts(parts: &[u8]) -> Vec<u8> {
    let mut bytes = write(&packet(Vec::new()));
    bytes.extend(parts);
    bytes
}

#[test]
fn the_bytes_are_the_ones_of_the_design() {
    assert_eq!(HEAD + SEAL + 28, 69, "an empty datagram on the network");
    assert_eq!(ROOM, 1159);
    let parts = vec![
        Part::Input(vec![
            Input {
                tick: 258,
                bytes: b"a",
            },
            Input {
                tick: 260,
                bytes: b"",
            },
        ]),
        Part::State(b"st"),
        Part::Reliable(Piece {
            number: 5,
            more: false,
            bytes: b"r",
        }),
        Part::Loose(b"l"),
    ];
    let bytes = write(&packet(parts.clone()));
    let mut wanted = vec![
        1, 7, 0, 0, 0, 40, 0, 0, 0, 0, 0, 0, 0, 3, 0, 0, 0, 0, 0, 0, 0, 2, 0, 0, 0,
    ];
    wanted.extend([2, 4, 1, 0, 0, 0, 0, 0, 0, 2, 2, 1, b'a', 0, 0]);
    wanted.extend([1, 2, 0, b's', b't']);
    wanted.extend([3, 5, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0, b'r']);
    wanted.extend([4, 1, 0, b'l']);
    assert_eq!(bytes, wanted);
    assert_eq!(Packet::read(&bytes).unwrap(), packet(parts));
}

#[test]
fn numbers_over_the_end_of_the_mask_are_old() {
    let told = Acknowledged {
        newest: 100,
        mask: u32::MAX,
    };
    assert!(!told.holds(101));
    assert!(told.holds(100));
    assert!(told.holds(99));
    assert!(told.holds(68), "the last of the 32");
    assert!(!told.holds(67));
    assert!(!told.holds(1));

    let told = Acknowledged {
        newest: 100,
        mask: 0b101,
    };
    let held: Vec<u64> = (0..=u64::from(u8::MAX))
        .filter(|n| told.holds(*n))
        .collect();
    assert_eq!(held, [97, 99, 100]);
    let nothing = Acknowledged::default();
    assert!(!nothing.holds(0) && !nothing.holds(1) && !nothing.holds(u64::MAX));
}

#[test]
fn a_mask_cannot_hold_a_number_below_one() {
    let head = |newest, mask| {
        let mut bytes = Vec::new();
        Packet::write_head(&mut bytes, 7, 1, Acknowledged { newest, mask });
        bytes
    };
    for (newest, mask) in [(0, 0), (1, 0), (2, 1), (32, u32::MAX >> 1), (33, u32::MAX)] {
        assert!(
            Packet::read(&head(newest, mask)).is_ok(),
            "{newest} {mask:b}"
        );
    }
    for (newest, mask) in [(0, 1), (1, 1), (2, 0b10), (32, 1 << 31)] {
        assert!(
            refused(&head(newest, mask)).contains("below one"),
            "{newest}"
        );
    }
}

#[test]
fn every_limit_is_checked_at_its_edge() {
    let sized = |channel: u8, length: usize| {
        let mut part = vec![channel];
        part.extend((length as u16).to_le_bytes());
        part.resize(3 + length, 0);
        with_parts(&part)
    };
    let piece = |more: u8, length: usize| {
        let mut part = vec![3, 1, 0, 0, 0, 0, 0, 0, 0, more];
        part.extend((length as u16).to_le_bytes());
        part.resize(12 + length, 0);
        with_parts(&part)
    };
    assert!(Packet::read(&sized(4, LOOSE_LIMIT)).is_ok());
    assert!(refused(&sized(4, LOOSE_LIMIT + 1)).contains("over its limit"));
    assert!(Packet::read(&sized(1, ROOM - 3)).is_ok());
    assert!(refused(&sized(1, ROOM - 2)).contains("too long"));
    assert!(refused(&with_parts(&[1, 0xff, 0xff])).contains("over its limit"));
    assert!(Packet::read(&piece(0, PIECE)).is_ok());
    assert!(refused(&piece(0, PIECE + 1)).contains("over its limit"));
    assert!(Packet::read(&piece(1, PIECE)).is_ok());
    assert!(refused(&piece(1, PIECE - 1)).contains("not full"));
    assert!(refused(&piece(2, PIECE)).contains("neither 0 nor 1"));
    assert!(refused(&with_parts(&[5])).contains("channel is unknown"));
    assert!(refused(&with_parts(&[1, 4, 0, 1, 2, 3])).contains("too early"));

    let mut other = with_parts(&[]);
    other[0] = 2;
    assert!(refused(&other).contains("kind"));
    let mut zero = with_parts(&[]);
    zero[5] = 0;
    assert!(refused(&zero).contains("number is zero"));
    for length in 0..HEAD {
        assert!(refused(&with_parts(&[])[..length]).contains("too early"));
    }
    assert_eq!(MAX_DATAGRAM - SEAL, HEAD + ROOM);
}

#[test]
fn inputs_go_from_old_to_new_and_end_at_the_newest() {
    let input = |newest: u64, entries: &[u8]| {
        let mut part = vec![2];
        part.extend(newest.to_le_bytes());
        part.extend(entries);
        with_parts(&part)
    };
    let last = INPUT_TICKS as u8 - 1;
    assert!(Packet::read(&input(31, &[2, last, 0, 0, 0])).is_ok());
    assert!(refused(&input(99, &[2, last + 1, 0, 0, 0])).contains("over its limit"));
    assert!(refused(&input(30, &[2, last, 0, 0, 0])).contains("before the first tick"));
    assert!(refused(&input(9, &[2, 1, 0, 1, 0])).contains("out of order"));
    assert!(refused(&input(9, &[2, 0, 0, 1, 0])).contains("out of order"));
    assert!(refused(&input(9, &[1, 1, 0])).contains("newest input is missing"));
    assert!(refused(&input(9, &[0])).contains("newest input is missing"));
    assert!(refused(&input(9, &[255, 0, 0])).contains("too early"));
    let mut long = vec![1, 0, INPUT_LIMIT as u8];
    long.resize(3 + INPUT_LIMIT, 0);
    assert!(Packet::read(&input(9, &long)).is_ok());
    long[2] += 1;
    long.push(0);
    assert!(refused(&input(9, &long)).contains("over its limit"));
}

/// Bytes that start as a datagram does, so the reader gets past the head.
fn almost_a_datagram() -> impl Strategy<Value = Vec<u8>> {
    let part = prop_oneof![
        (prop::sample::select(vec![1_u8, 4]), 0_u16..40, 0_usize..40).prop_map(
            |(channel, length, real)| {
                let mut part = vec![channel];
                part.extend(length.to_le_bytes());
                part.resize(3 + if real < 30 { usize::from(length) } else { real }, 9);
                part
            }
        ),
        (0_u64..100, prop::collection::vec((0_u8..40, 0_u8..5), 0..5)).prop_map(
            |(newest, inputs)| {
                let mut part = vec![2];
                part.extend(newest.to_le_bytes());
                part.push(inputs.len() as u8);
                for (back, length) in inputs {
                    part.extend([back, length]);
                    part.extend(vec![1; length.into()]);
                }
                part
            }
        ),
        (any::<u64>(), 0_u8..3, 0_u16..520).prop_map(|(number, more, length)| {
            let mut part = vec![3];
            part.extend(number.to_le_bytes());
            part.push(more);
            part.extend(length.to_le_bytes());
            part.resize(12 + usize::from(length), 3);
            part
        }),
        prop::collection::vec(any::<u8>(), 0..8),
    ];
    (
        any::<u32>(),
        0_u64..50,
        0_u64..50,
        any::<u32>(),
        prop::collection::vec(part, 0..4),
    )
        .prop_map(|(connection, number, newest, mask, parts)| {
            let mut bytes = Vec::new();
            let mask = mask >> 32_u64.saturating_sub(newest).min(31);
            Packet::write_head(
                &mut bytes,
                connection,
                number,
                Acknowledged { newest, mask },
            );
            bytes.extend(parts.concat());
            bytes
        })
}

proptest! {
    /// Whatever comes, the reader refuses it or understands every byte of it: writing what it
    /// understood gives the same bytes, so nothing was read past an end or guessed.
    #[test]
    fn the_reader_understands_every_byte_or_refuses(
        bytes in prop_oneof![
            4 => almost_a_datagram(),
            1 => prop::collection::vec(any::<u8>(), 0..1_300),
        ],
    ) {
        match Packet::read(&bytes) {
            Ok(packet) => {
                prop_assert!(packet.parts.len() <= bytes.len() / 3);
                prop_assert_eq!(write(&packet), bytes);
            }
            Err(error) => prop_assert_eq!(error.code(), errors::DATAGRAM_DAMAGED.code),
        }
    }
}
