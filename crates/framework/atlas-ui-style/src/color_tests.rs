//! Colour maths: hex, contrast, OKLCH.

use crate::color::{contrast_ratio, relative_luminance, Oklch, Rgba};

#[test]
fn hex_round_trips_and_rejects_bad_text() {
    let c = Rgba::parse_hex("#1a2B3c").unwrap();
    assert_eq!((c.r, c.g, c.b, c.a), (0x1a, 0x2b, 0x3c, 255));
    assert_eq!(c.to_string(), "#1a2b3c");
    let t = Rgba::parse_hex("#00000080").unwrap();
    assert_eq!(t.a, 0x80);
    assert_eq!(t.to_string(), "#00000080");
    for bad in [
        "",
        "#",
        "123456",
        "#12345",
        "#1234567",
        "#123456789",
        "#gg0000",
        "#12 456",
        "#+12345",
        "#é2345", // lang-ignore
    ] {
        assert!(Rgba::parse_hex(bad).is_none(), "{bad:?} must be refused");
    }
}

#[test]
fn black_and_white_have_the_extreme_contrast() {
    let black = Rgba::rgb(0, 0, 0);
    let white = Rgba::rgb(255, 255, 255);
    assert!((relative_luminance(white) - 1.0).abs() < 1e-9);
    assert!(relative_luminance(black).abs() < 1e-12);
    assert!((contrast_ratio(black, white) - 21.0).abs() < 1e-9);
    assert!(
        (contrast_ratio(white, black) - 21.0).abs() < 1e-9,
        "symmetric"
    );
    assert!((contrast_ratio(white, white) - 1.0).abs() < 1e-12);
}

#[test]
fn contrast_matches_published_wcag_values() {
    // #767676 on white is the classic 4.54:1 pair; #777777 is 4.48:1.
    let white = Rgba::rgb(255, 255, 255);
    let a = contrast_ratio(Rgba::rgb(0x76, 0x76, 0x76), white);
    let b = contrast_ratio(Rgba::rgb(0x77, 0x77, 0x77), white);
    assert!((a - 4.54).abs() < 0.005, "{a}");
    assert!((b - 4.48).abs() < 0.005, "{b}");
    // Mid grey luminance: ((0x80/255 + 0.055)/1.055)^2.4.
    assert!((relative_luminance(Rgba::rgb(128, 128, 128)) - 0.2159).abs() < 0.001);
}

#[test]
fn each_channel_has_its_own_luminance_weight() {
    let r = relative_luminance(Rgba::rgb(255, 0, 0));
    let g = relative_luminance(Rgba::rgb(0, 255, 0));
    let b = relative_luminance(Rgba::rgb(0, 0, 255));
    assert!((r - 0.2126).abs() < 1e-4);
    assert!((g - 0.7152).abs() < 1e-4);
    assert!((b - 0.0722).abs() < 1e-4);
}

#[test]
fn oklch_extremes_and_known_colours() {
    assert_eq!(Oklch::new(0.0, 0.0, 0.0).to_rgba(), Rgba::rgb(0, 0, 0));
    assert_eq!(
        Oklch::new(1.0, 0.0, 0.0).to_rgba(),
        Rgba::rgb(255, 255, 255)
    );
    let grey = Oklch::new(0.5981, 0.0, 0.0).to_rgba();
    assert!(grey.r.abs_diff(128) <= 1 && grey.r == grey.g && grey.g == grey.b);
    // Pure sRGB red in OKLCH is about (0.628, 0.2577, 29.23 degrees).
    let red = Oklch::new(0.6280, 0.2577, 29.23).to_rgba();
    assert!(red.r >= 253 && red.g <= 3 && red.b <= 3, "{red}");
}

#[test]
fn oklch_converts_back_close_to_the_original() {
    for rgba in [
        Rgba::rgb(10, 200, 90),
        Rgba::rgb(250, 30, 30),
        Rgba::rgb(40, 40, 60),
        Rgba::rgb(200, 200, 200),
    ] {
        let back = Oklch::from_rgba(rgba).to_rgba();
        assert!(
            back.r.abs_diff(rgba.r) <= 1
                && back.g.abs_diff(rgba.g) <= 1
                && back.b.abs_diff(rgba.b) <= 1,
            "{rgba} -> {back}"
        );
    }
}

#[test]
fn out_of_gamut_colours_lose_chroma_not_lightness() {
    let c = Oklch::new(0.9, 0.4, 150.0);
    let rgba = c.to_rgba();
    let back = Oklch::from_rgba(rgba);
    assert!((back.l - 0.9).abs() < 0.02, "lightness kept: {}", back.l);
    assert!(back.c < 0.4, "chroma reduced");
}

#[test]
fn lightness_orders_luminance() {
    let mut last = -1.0;
    for step in 0..=20 {
        let l = f64::from(step) / 20.0;
        let y = relative_luminance(Oklch::new(l, 0.02, 250.0).to_rgba());
        assert!(y >= last, "luminance must not fall as lightness rises");
        last = y;
    }
}

#[test]
fn compositing_over_a_background() {
    let over = Rgba {
        r: 0,
        g: 0,
        b: 0,
        a: 128,
    }
    .over(Rgba::rgb(255, 255, 255));
    assert_eq!(over.a, 255);
    assert!(over.r.abs_diff(127) <= 1);
    assert_eq!(
        Rgba::rgb(9, 9, 9).over(Rgba::rgb(200, 0, 0)),
        Rgba::rgb(9, 9, 9)
    );
    assert_eq!(
        Rgba {
            r: 9,
            g: 9,
            b: 9,
            a: 0
        }
        .over(Rgba::rgb(200, 0, 0)),
        Rgba::rgb(200, 0, 0)
    );
}
