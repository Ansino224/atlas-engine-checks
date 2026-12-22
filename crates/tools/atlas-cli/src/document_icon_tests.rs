//! The icon of the `.atl` files: a page with the app icon's mark, at every size of the shell.

use atlas_image::Image;

use super::{document_icon, document_icon_resources, EDGE, PAGE};
use crate::icon::app_icon_resources;
use crate::pe_resources::{Id, GROUP_ICON, ICON};

const SIDES: [u32; 6] = [16, 24, 32, 48, 64, 256];
/// The mark's colour, as the app icon's.
const ACCENT: [u8; 4] = [0x4c, 0x8d, 0xff, 0xff];

fn at(icon: &Image, x: u32, y: u32) -> [u8; 4] {
    icon.pixel(x, y).unwrap()
}

#[test]
fn the_document_icon_is_a_page_with_the_mark() {
    for side in SIDES {
        let icon = document_icon(side).unwrap();
        assert_eq!((icon.width(), icon.height()), (side, side));
        let middle = side / 2;
        // Clear beside the page and above its folded corner, the flap below the fold.
        for y in 0..side {
            assert_eq!(at(&icon, side / 8 - 1, y)[3], 0, "{side}");
            assert_eq!(at(&icon, side - side / 8, y)[3], 0, "{side}");
        }
        let corner = side - side / 8 - 1;
        assert_eq!(at(&icon, corner, side / 32)[3], 0, "{side}");
        let flap = corner + 1 - side / 4;
        assert_eq!(at(&icon, flap, side / 32 + side / 4 - 1), EDGE, "{side}");
        // The page is whole: nothing inside it is clear.
        for y in side / 2..side - side / 32 {
            for x in side / 8..side - side / 8 {
                assert_eq!(at(&icon, x, y)[3], 0xff, "{side}: ({x}, {y})");
            }
        }
        assert_eq!(at(&icon, middle, side * 15 / 16 - 1), PAGE, "{side}");
        // The mark: solid somewhere, in the middle half of the page, and the same on both sides.
        let mut marked = Vec::new();
        for y in 0..side {
            for x in 0..side {
                let pixel = at(&icon, x, y);
                if pixel[2] > 0x80 {
                    marked.push((x, y));
                    let twin = at(&icon, side - 1 - x, y);
                    assert_eq!(pixel, twin, "{side}: ({x}, {y})");
                }
            }
        }
        let rows = marked.iter().map(|p| p.1);
        let height = rows.clone().max().unwrap() - rows.min().unwrap() + 1;
        assert!(
            (side * 4 / 10..=side * 7 / 10).contains(&height),
            "{side}: {height}"
        );
        assert!(
            marked.iter().any(|p| at(&icon, p.0, p.1) == ACCENT),
            "{side}"
        );
    }
}

#[test]
fn two_icons_share_no_resource() {
    let mut all = app_icon_resources().unwrap();
    all.extend(document_icon_resources().unwrap());
    let ids = |kind| {
        let of = all.iter().filter(|r| r.kind == Id::Number(kind));
        of.map(|r| r.name.clone()).collect::<Vec<_>>()
    };
    let numbers = |range: std::ops::RangeInclusive<u16>| range.map(Id::Number).collect::<Vec<_>>();
    assert_eq!(ids(ICON), numbers(1..=12));
    assert_eq!(ids(GROUP_ICON), numbers(1..=2));
    // The group names its own pictures: the id is the last field of each 14-byte entry.
    let group = all.iter().rfind(|r| r.kind == Id::Number(GROUP_ICON));
    let listed: Vec<u16> = group.unwrap().bytes[6..]
        .chunks(14)
        .map(|entry| u16::from_le_bytes([entry[12], entry[13]]))
        .collect();
    assert_eq!(listed, (7..=12).collect::<Vec<_>>());
}
