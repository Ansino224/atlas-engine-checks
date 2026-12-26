//! Prints the style gallery (one static HTML page) on standard output:
//! `cargo run -p atlas-ui-style --example gallery > docs/reference/ui-gallery.html`.

use std::io::Write;

fn main() {
    let html = atlas_ui_style::gallery::gallery_html();
    let mut out = std::io::stdout().lock();
    if out.write_all(html.as_bytes()).is_err() {
        std::process::exit(1);
    }
}
