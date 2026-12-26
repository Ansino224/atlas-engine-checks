# What differs from upstream

This folder is `lua-src 551.1.1` (crates.io, MIT) with only Lua 5.4.9, whose sources in it are those of lua.org. `[patch.crates-io]` in the root `Cargo.toml` puts it in the place of the crate that `mlua-sys` asks for. Each change is marked `ATLAS` and names its limitation. `git diff 1b73274da -- crates/framework/atlas-script-lua/lua-src` shows them all: that commit is the copy without a change.

## L-script-lua-25: where a key lies (`ltable.c`, `lobject.h`)

- **Mixed keys.** Upstream finds the place of a whole number, and of an object by its address, by the remainder by the size of the table, and of a float by its first 31 bits. So a script can put all its keys in one list, which every search goes through. `hashnumber` mixes all bits with the seed of the state, which strings already use. `Table` has a new field for it (`seed`), because a search is not given the state; a table takes 64 bytes instead of 56.

## L-script-lua-28 and 29: nothing follows the seed or an address (`ltable.c`, `ltable.h`, `lobject.h`, `lstring.c`)

Upstream puts a key at the place that its hash gives, so the order of the places follows the seed and the addresses. A script sees that order in more than `next`: the collector marks what it finds in it, and so ends a collection a little sooner or later, which moves what a weak table holds, what `#t` finds and the memory in use.

- **Keys lie in the order in which they came.** The hash part is one block: the heads of the lists, then the nodes. A new key takes the first node that never had one and becomes the head of its list; only the heads follow the hash. `lastfree` is the first free node, `next` in a node is an index plus one, and a place costs 28 bytes instead of 24. `getfreepos`, the moves of a node to its main position and `luaH_mainposition` (only for tests of Lua) are gone.
- **Places are not used again** until the table is built again, which is after a number of new keys, whatever they are. A key that comes back before that takes its old place, unless it was collected.
- **A key in use comes before one that is gone** in its list, as the newest is the head. `next` looks for a collected key by its address, which a new object may have by now: when it met the one that was gone first, it went back to it for ever. (L-script-lua-29. Its first patch, which took the address away from the dead key, is gone: this order leaves nothing for it to do.)
- **A long C string is not cached** (`luaS_new`): the cache goes by the address of the string in the program.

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
