//! The sample rows of the `RENDER` domain: the code, a one-line title and the program that
//! provokes it. One file per error domain, rows in code order, so packages adding codes of
//! different domains add rows in different files. The `sample!` macro is in `samples.rs`.

// Clippy accepts a wildcard of `super` when the crate is built for tests, so the expectation holds only otherwise.
#[cfg_attr(
    not(test),
    expect(
        clippy::wildcard_imports,
        reason = "the rows name every program of the domain and a list of names would hide them"
    )
)]
use super::*;

pub(super) const ROWS: &[Sample] = &[
    sample!(
        "ATL-RENDER-0001",
        "A mesh whose index points outside its vertices",
        render_0001
    ),
    sample!(
        "ATL-RENDER-0003",
        "A draw item that names a mesh nobody added",
        render_0003
    ),
    sample!(
        "ATL-RENDER-0004",
        "A pass that reads what no pass writes",
        render_0004
    ),
    sample!(
        "ATL-RENDER-0005",
        "Passes that depend on each other in a cycle",
        render_0005
    ),
    sample!(
        "ATL-RENDER-0006",
        "A pass the device cannot run and that has no fallback",
        render_0006
    ),
    sample!(
        "ATL-RENDER-0007",
        "A fallback that reads more than the pass it replaces",
        render_0007
    ),
    sample!(
        "ATL-RENDER-0008",
        "Two passes with the same name",
        render_0008
    ),
    sample!(
        "ATL-RENDER-0009",
        "A resource with three samples and one with no size",
        render_0009
    ),
    sample!(
        "ATL-RENDER-0011",
        "A draw item that names a texture nobody added",
        render_0011
    ),
    sample!("ATL-RENDER-0012", "A texture with no pixels", render_0012),
    sample!(
        "ATL-RENDER-0013",
        "Ten point lights in view of a list of eight",
        render_0013
    ),
    sample!(
        "ATL-RENDER-0014",
        "A material rougher than fully rough",
        render_0014
    ),
    sample!(
        "ATL-RENDER-0015",
        "A draw item that names a material nobody added",
        render_0015
    ),
    sample!(
        "ATL-RENDER-0016",
        "Eight samples per pixel on a device that has four",
        render_0016
    ),
    sample!(
        "ATL-RENDER-0017",
        "Four sun cascades whose first one ends past the shadow distance",
        render_0017
    ),
    sample!(
        "ATL-RENDER-0018",
        "A host draws a view whose camera sees an item that shows the view",
        render_0018
    ),
    sample!(
        "ATL-RENDER-0019",
        "A picture removed while a material still samples it",
        render_0019
    ),
    sample!(
        "ATL-RENDER-0020",
        "A graphics driver that cannot build the pipeline of the shadows",
        render_0020
    ),
];
