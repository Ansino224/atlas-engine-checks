# What differs from upstream

This folder is `lua-src 551.1.1` (crates.io, MIT) with only Lua 5.4.9, whose sources in it are those of lua.org. `[patch.crates-io]` in the root `Cargo.toml` puts it in the place of the crate that `mlua-sys` asks for. Each change is marked `ATLAS` and names its limitation. `git diff 1b73274da -- crates/framework/atlas-script-lua/lua-src` shows them all: that commit is the copy without a change.

## L-script-lua-25: where a key lies (`ltable.c`, `lobject.h`)

- **Mixed keys.** Upstream finds the place of a whole number, and of an object by its address, by the remainder by the size of the table, and of a float by its first 31 bits. So a script can put all its keys in one list, which every search goes through. `hashnumber` mixes all bits with the seed of the state, which strings already use. `Table` has a new field for it (`seed`), because a search is not given the state; a table takes 64 bytes instead of 56.
- **Places are not used again.** Upstream gives the place of a key that is gone to any new key that hashes to it. Then lists of different hashes join, and how soon a table is built again follows where its keys lie, which follows the seed. A script would see it in `#t` of a list with holes and in the memory in use. Here each new key takes a place that never had one, so a table is built again after a number of new keys that is the same on every run. A key that comes back before that takes its old place, as upstream.
- **A dead key loses its address when a new key takes it** (L-script-lua-29). `next` finds the place of a key by its address among the dead ones too, and the collector marks the key of an emptied place as dead even when its text or table is in use. When that key comes back, upstream puts it in the place it had or before it; here it comes after it in the list, so `next` would find the dead one and go on from there, for ever. The new key goes through its list once more, as the search before it did.

## L-script-lua-26: what a table costs (`ltable.c`, `ltable.h`, `lbaselib.c`)

- `tablework(t [, key])` in the base library gives the places of `t`, used or not, and how many of them the search for `key` may look at. The sandbox takes it away from scripts and pays by it; the tests ask it instead of a clock.

## L-script-lua-27: the text of a `NaN` (`lobject.c`)

- `tostringbuff` writes `nan` for every `NaN`. Upstream gives it to `sprintf`, which shows the sign that the processor chose: `-nan(ind)` on Windows and `-nan` on Linux for the `0 / 0` of an x86-64, `nan` on aarch64. `..` and `table.concat` make their text here, where nothing of the sandbox sees it; `string.format` and `string.pack` get the one `NaN` from the sandbox.

## The build (`src/lib.rs`, `Cargo.toml`)

- A change of these sources builds them again (`rerun-if-changed`). The manifest is written by hand and leaves out the tests; the other versions of Lua are not here.

## A new version of Lua

1. Copy the sources of the new `lua-src` over these, with its version in `Cargo.toml`, and commit them without a change.
2. Make the marked changes again, and name that commit above.
3. Run `cargo test -p atlas-script-lua`. `our_copy_of_lua_is_the_one_in_use` fails when Cargo no longer takes this copy, and the rest of `tests/integration/sandbox/places.rs` or `nan.rs` beside it when a change is missing.
