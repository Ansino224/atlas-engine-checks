//! Mip chains: every level down to one texel, box filtered in linear light for sRGB data,
//! with the exact weights of an odd side, and the downsizing of a picture to a longest side.

use crate::mips::{mip_count, MipLevel};

fn level(width: u32, height: u32, rgba: Vec<u8>) -> MipLevel {
    MipLevel::new(width, height, rgba).unwrap()
}

fn flat(width: u32, height: u32, texel: [u8; 4]) -> MipLevel {
    level(width, height, texel.repeat((width * height) as usize))
}

#[test]
fn mip_chain_has_every_level_down_to_one_texel() {
    for (size, expected) in [
        ((8, 8), vec![(4, 4), (2, 2), (1, 1)]),
        ((16, 4), vec![(8, 2), (4, 1), (2, 1), (1, 1)]),
        ((5, 3), vec![(2, 1), (1, 1)]),
        ((1, 7), vec![(1, 3), (1, 1)]),
        ((1, 1), vec![]),
    ] {
        let source = flat(size.0, size.1, [10, 20, 30, 255]);
        let chain = source.chain(true);
        let sizes: Vec<(u32, u32)> = chain.iter().map(|l| (l.width(), l.height())).collect();
        assert_eq!(sizes, expected, "{size:?}");
        assert_eq!(mip_count(size.0, size.1) as usize, expected.len() + 1);
        for l in &chain {
            assert_eq!(l.rgba().len(), (l.width() * l.height() * 4) as usize);
        }
    }
    assert_eq!(mip_count(16_384, 1), 15);
    assert_eq!(mip_count(0, 4), 0);
}

#[test]
fn mip_levels_are_srgb_correct_box_filtered() {
    // Two black and two white texels: half the light, which sRGB writes as 188, not 128.
    let checker = level(
        2,
        2,
        [
            [0, 0, 0, 0],
            [255, 255, 255, 255],
            [255, 255, 255, 255],
            [0, 0, 0, 0],
        ]
        .concat(),
    );
    assert_eq!(checker.half(true).rgba(), &[188, 188, 188, 128]);
    assert_eq!(checker.half(false).rgba(), &[128, 128, 128, 128]);
    // An odd side weighs its three texels by what each dest texel covers (1/3 each here).
    let odd = level(
        3,
        1,
        [[0, 0, 0, 0], [90, 90, 90, 90], [255, 255, 255, 255]].concat(),
    );
    assert_eq!(odd.half(false).rgba(), &[115, 115, 115, 115]);
    // 5 wide: dest 0 covers texels 0 and 1 and half of 2 (weights 0.4, 0.4, 0.2); dest 1
    // covers the other half of 2, then 3 and 4 (0.2, 0.4, 0.4).
    let five = level(
        5,
        1,
        [0_u8, 0, 100, 255, 255].map(|v| [v, v, v, 255]).concat(),
    );
    let half = five.half(false);
    assert_eq!(
        half.rgba(),
        &[[20, 20, 20, 255], [224, 224, 224, 255]].concat()
    );
    // A flat picture stays flat at every level, for every value in both spaces.
    for v in 0..=255_u8 {
        for srgb in [true, false] {
            let chain = flat(6, 3, [v, v, v, v]).chain(srgb);
            assert!(
                chain.iter().all(|l| l.rgba().iter().all(|&c| c == v)),
                "{v} {srgb}"
            );
        }
    }
    // The same input gives the same bytes (no platform float function on the path).
    let picture = level(7, 5, (0..140).map(|i| (i * 37 % 256) as u8).collect());
    assert_eq!(picture.chain(true), picture.chain(true));
}

#[test]
fn fit_halves_until_the_longest_side_fits() {
    let big = flat(20, 6, [200, 100, 50, 255]);
    let fitted = big.clone().fit(true, 8);
    assert_eq!((fitted.width(), fitted.height()), (5, 1));
    assert!(fitted.rgba().chunks(4).all(|t| t == [200, 100, 50, 255]));
    let same = big.clone().fit(true, 20);
    assert_eq!(same, big);
    let tiny = big.fit(false, 1);
    assert_eq!((tiny.width(), tiny.height()), (1, 1));
}

#[test]
fn a_level_of_the_wrong_length_is_refused() {
    assert!(MipLevel::new(2, 2, vec![0; 15]).is_err());
    assert!(MipLevel::new(0, 2, Vec::new()).is_err());
    assert!(MipLevel::new(2, 2, vec![0; 16]).is_ok());
}
