//! Writes the mockup kit (`docs/design/studio/mockup-kit/atlas-studio.css`) from the Studio
//! theme: `cargo run -p atlas-ui-style --example mockup_css`. With `-- --stdout` it prints the
//! kit instead.

use std::io::Write;
use std::path::Path;

use atlas_ui_style::mockup_css::{mockup_css, KIT_PATH};

fn main() {
    let css = mockup_css();
    let written = if std::env::args().any(|a| a == "--stdout") {
        std::io::stdout().lock().write_all(css.as_bytes()).is_ok()
    } else {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../..")
            .join(KIT_PATH);
        path.parent()
            .is_some_and(|dir| std::fs::create_dir_all(dir).is_ok())
            && std::fs::write(&path, css).is_ok()
    };
    if !written {
        std::process::exit(1);
    }
}
