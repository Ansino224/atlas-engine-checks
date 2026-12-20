//! The sample rows of the `IMPORT` domain: the code, a one-line title and the program that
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
    sample!("ATL-IMPORT-0001", "A file that is not a PNG", import_0001),
    sample!("ATL-IMPORT-0002", "A PNG cut short", import_0002),
    sample!("ATL-IMPORT-0003", "A PNG over the size limit", import_0003),
    sample!("ATL-IMPORT-0004", "A file no importer accepts", import_0004),
    sample!(
        "ATL-IMPORT-0005",
        "Import settings with an unknown key",
        import_0005
    ),
    sample!(
        "ATL-IMPORT-0007",
        "A model file that is not valid JSON",
        import_0007
    ),
    sample!(
        "ATL-IMPORT-0008",
        "A model with more nodes than the limit",
        import_0008
    ),
    sample!(
        "ATL-IMPORT-0009",
        "A buffer view that reaches past its buffer",
        import_0009
    ),
    sample!("ATL-IMPORT-0010", "Positions that hold a NaN", import_0010),
    sample!(
        "ATL-IMPORT-0011",
        "A required extension the importer does not read",
        import_0011
    ),
    sample!(
        "ATL-IMPORT-0012",
        "A model packed with mesh compression",
        import_0012
    ),
    sample!(
        "ATL-IMPORT-0013",
        "A buffer that is a network address",
        import_0013
    ),
    sample!(
        "ATL-IMPORT-0015",
        "An animation the importer leaves out",
        import_0015
    ),
    sample!("ATL-IMPORT-0016", "A JPEG cut short", import_0016),
    sample!(
        "ATL-IMPORT-0017",
        "A WAV file cut after its header",
        import_0017
    ),
    sample!(
        "ATL-IMPORT-0018",
        "A skin whose joint is not a node",
        import_0018
    ),
    sample!(
        "ATL-IMPORT-0019",
        "Joint indices stored as floats",
        import_0019
    ),
    sample!(
        "ATL-IMPORT-0020",
        "An animation channel on a missing node",
        import_0020
    ),
    sample!(
        "ATL-IMPORT-0021",
        "A node key glTF does not define",
        import_0021
    ),
];
