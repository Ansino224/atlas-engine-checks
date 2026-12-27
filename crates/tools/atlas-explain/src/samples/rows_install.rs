//! The sample rows of the `INSTALL` domain: the code, a one-line title and the program that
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
        "ATL-INSTALL-0001",
        "Reading another document as the install manifest",
        install_0001
    ),
    sample!(
        "ATL-INSTALL-0002",
        "An install path that climbs out of the install folder",
        install_0002
    ),
    sample!(
        "ATL-INSTALL-0003",
        "Planning an uninstall in a folder without a sentinel",
        install_0003
    ),
    sample!(
        "ATL-INSTALL-0004",
        "An install folder that holds a project",
        install_0004
    ),
    sample!(
        "ATL-INSTALL-0005",
        "A drive root as the install folder",
        install_0005
    ),
    sample!(
        "ATL-INSTALL-0006",
        "Keeping a group that does not exist",
        install_0006
    ),
    sample!(
        "ATL-INSTALL-0008",
        "Reading a file that is not a zip as the payload",
        install_0008
    ),
    sample!(
        "ATL-INSTALL-0009",
        "Writing one name twice into the payload",
        install_0009
    ),
    sample!(
        "ATL-INSTALL-0010",
        "A payload with one byte changed after it was written",
        install_0010
    ),
    sample!(
        "ATL-INSTALL-0011",
        "A payload entry over the reader's limits",
        install_0011
    ),
    sample!(
        "ATL-INSTALL-0012",
        "A shortcut to a program named by a relative path",
        install_0012
    ),
    sample!(
        "ATL-INSTALL-0013",
        "Reading a file that is not a shortcut as one",
        install_0013
    ),
    sample!(
        "ATL-INSTALL-0014",
        "Installing over folders a development build made, without --yes",
        install_0014
    ),
    sample!(
        "ATL-INSTALL-0015",
        "Installing a release whose installed copy has other files",
        install_0015
    ),
    sample!(
        "ATL-INSTALL-0016",
        "Uninstalling while the Atlas Hub is open",
        install_0016
    ),
    sample!(
        "ATL-INSTALL-0017",
        "Listing the update sources of a folder with no install",
        install_0017
    ),
    sample!(
        "ATL-INSTALL-0018",
        "A GitHub source without its owner",
        install_0018
    ),
    sample!(
        "ATL-INSTALL-0019",
        "Asking for the GitHub sign-in without the GitHub command line",
        install_0019
    ),
    sample!(
        "ATL-INSTALL-0020",
        "Checking for updates before a source is added",
        install_0020
    ),
    sample!(
        "ATL-INSTALL-0021",
        "Checking a GitHub source without the GitHub command line",
        install_0021
    ),
    sample!(
        "ATL-INSTALL-0022",
        "Going back on an install that was never updated",
        install_0022
    ),
];
