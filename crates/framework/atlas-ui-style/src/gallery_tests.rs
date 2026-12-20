//! Tests of `gallery`: the page shows everything and the committed copy is current.

use crate::component::Component;
use crate::gallery::gallery_html;
use crate::icons::Icon;
use crate::status::Status;
use crate::theme::ThemeKind;

#[test]
fn the_page_shows_every_component_by_name() {
    let html = gallery_html();
    for component in Component::ALL {
        assert!(
            html.contains(component.name()),
            "{} missing",
            component.name()
        );
    }
}

#[test]
fn the_page_has_every_theme() {
    let html = gallery_html();
    for kind in ThemeKind::ALL {
        assert!(html.contains(kind.name()), "{} missing", kind.name());
    }
}

#[test]
fn the_page_is_self_contained() {
    let html = gallery_html();
    assert!(html.starts_with("<!doctype html>") || html.starts_with("<!DOCTYPE html>"));
    assert!(!html.contains("<script"), "no script");
    assert!(
        !html.contains("src=\"http") && !html.contains("href=\"http"),
        "no external file"
    );
    assert!(html.contains("viewport"), "responsive at phone width");
}

#[test]
fn the_same_input_gives_the_same_page() {
    assert_eq!(gallery_html(), gallery_html());
}

#[test]
fn the_committed_copy_is_current() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../docs/reference/ui-gallery.html");
    let committed = std::fs::read_to_string(&path).unwrap_or_default();
    let norm = |s: &str| s.replace("\r\n", "\n").trim_end().to_owned();
    assert_eq!(
        norm(&committed),
        norm(&gallery_html()),
        "docs/reference/ui-gallery.html is stale: run 'cargo run -p atlas-ui-style --example gallery > docs/reference/ui-gallery.html'"
    );
}

#[test]
fn the_page_is_plain_ascii_and_a_reasonable_size() {
    let html = gallery_html();
    assert!(html.is_ascii(), "entities, not raw characters");
    assert!(html.len() < 1_500_000, "{} bytes", html.len());
}

#[test]
fn the_showcase_shows_the_new_language_in_every_theme() {
    let html = gallery_html();
    for id in [
        "id=\"showcase\"",
        "id=\"palette\"",
        "id=\"tasks\"",
        "id=\"inspector\"",
        "id=\"icons\"",
        "id=\"status\"",
        "id=\"type\"",
        "id=\"palettes\"",
    ] {
        assert!(html.contains(id), "{id} missing");
    }
    for kind in ThemeKind::ALL {
        let needle = format!(
            "class=\"stage showcase d-compact\" data-theme=\"{}\"",
            kind.name()
        );
        assert_eq!(html.matches(&needle).count(), 1, "{}", kind.name());
    }
    for class in [
        "c-keycap",
        "c-filter_chip",
        "c-group_header",
        "c-list_row",
        "c-command_palette",
        "c-palette_row",
        "c-palette_input",
        "c-sidebar_item",
        "c-section_label",
    ] {
        assert!(html.contains(class), "{class} is never drawn");
    }
}

#[test]
fn the_palette_mock_has_sections_a_footer_and_hints() {
    let html = gallery_html();
    for text in [
        "Suggestions",
        "Commands",
        "Open",
        "Actions",
        "Ask",
        "Tab",
        "Enter",
        "Ctrl",
    ] {
        assert!(html.contains(text), "{text} missing from the palette");
    }
}

#[test]
fn samples_are_real_engine_content_never_filler() {
    let html = gallery_html();
    assert!(!html.to_lowercase().contains("lorem"));
    assert!(html.contains("ATL-"), "error and task codes");
    assert!(html.contains(" ms"), "frame times in milliseconds");
    for sample in ["crate_wood_01", "CharacterBody", "Crane"] {
        assert!(html.contains(sample), "{sample}");
    }
}

#[test]
fn every_icon_and_status_has_a_swatch() {
    let html = gallery_html();
    for icon in Icon::ALL {
        assert!(
            html.contains(&format!("<code>{}</code>", icon.name())),
            "{}",
            icon.name()
        );
    }
    for status in Status::ALL {
        assert!(
            html.contains(&format!("st-{}", status.name())),
            "{}",
            status.name()
        );
    }
}

#[test]
fn the_add_filter_chip_is_dashed_and_other_chips_are_not() {
    let html = gallery_html();
    assert!(html.contains(".c-filter_chip.s-rest{") && html.contains("border-style:dashed"));
    // Only filter chip rules switch the edge to dashed.
    for line in html.lines().filter(|l| l.contains("border-style:dashed")) {
        assert!(line.contains(".c-filter_chip"), "{line}");
    }
}

#[test]
fn light_and_dark_are_both_designed_for_the_page_itself() {
    let html = gallery_html();
    assert!(html.contains("prefers-color-scheme:dark"));
    assert!(html.contains(":root{"));
    assert!(html.contains("prefers-reduced-motion"));
}
