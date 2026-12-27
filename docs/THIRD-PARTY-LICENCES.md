# Third-party licences

Atlas itself is under the [Atlas Engine Licence](../LICENSE.md); these are its Third-Party Parts, each under its own licence.

Every third-party package of the workspace, with its licence; every licence text once is in [third-party-licence-texts.txt](reference/third-party-licence-texts.txt) (a text file, because the language check reads the pages and a licence stays as its authors wrote it). Generated; do not edit. Regenerate with `ATLAS_UPDATE_NOTICES=1 cargo test -p atlas-cli --lib notices` (the test `the_third_party_document_is_current` fails when it is stale). Why each direct dependency is used: [dependencies](dependencies.md). What an export writes: [build system](design/distribution/build-system.md) section 6.1.

Where used: `runner` is linked by the runner on Windows x64, with the features the whole workspace turns on (a runner built alone links fewer, for example no clipboard); `Studio and tools` is in an engine program but never in a game; `build or test` runs while building or testing; `optional feature` is behind a feature that is off; `other platforms` is not built on Windows x64.

## Packages

| Name | Version | Licence | Where used | Repository |
|---|---|---|---|---|
| Inter (font) | 4.1 | OFL-1.1 | Studio and tools | https://github.com/rsms/inter |
| JetBrains Mono (font) | 2.304 | OFL-1.1 | Studio and tools | https://github.com/JetBrains/JetBrainsMono |
| Lua | 5.4.9 | MIT | runner | https://www.lua.org/ |
| Noto Sans (font) | 2.015 | OFL-1.1 | runner | https://github.com/notofonts/latin-greek-cyrillic |
| Rust standard library | 1.97 | MIT OR Apache-2.0 | runner | https://github.com/rust-lang/rust |
| ab_glyph | 0.2.32 | Apache-2.0 | other platforms | https://github.com/alexheretic/ab-glyph |
| ab_glyph_rasterizer | 0.1.10 | Apache-2.0 | other platforms | https://github.com/alexheretic/ab-glyph |
| aead | 0.6.1 | MIT OR Apache-2.0 | Studio and tools | https://github.com/RustCrypto/traits |
| ahash | 0.8.12 | MIT OR Apache-2.0 | other platforms | https://github.com/tkaitchuck/ahash |
| allocator-api2 | 0.2.21 | MIT OR Apache-2.0 | runner | https://github.com/zakarumych/allocator-api2 |
| alsa | 0.11.0 | Apache-2.0/MIT | other platforms | https://github.com/diwic/alsa-rs |
| alsa-sys | 0.4.0 | MIT | other platforms | https://github.com/diwic/alsa-sys |
| android-activity | 0.6.1 | MIT OR Apache-2.0 | other platforms | https://github.com/rust-mobile/android-activity |
| android-properties | 0.2.2 | MIT | other platforms | https://github.com/miklelappo/android-properties |
| android_system_properties | 0.1.6 | MIT OR Apache-2.0 | other platforms | https://github.com/nical/android_system_properties |
| anstyle | 1.0.14 | MIT OR Apache-2.0 | build or test | https://github.com/rust-cli/anstyle.git |
| approx | 0.5.1 | Apache-2.0 | runner | https://github.com/brendanzab/approx |
| arboard | 3.7.0 | MIT OR Apache-2.0 | runner | https://github.com/1Password/arboard |
| arrayref | 0.3.9 | BSD-2-Clause | other platforms | https://github.com/droundy/arrayref |
| arrayvec | 0.7.8 | MIT OR Apache-2.0 | runner | https://github.com/bluss/arrayvec |
| as-raw-xcb-connection | 1.0.1 | MIT OR Apache-2.0 | other platforms | https://github.com/psychon/as-raw-xcb-connection |
| ash | 0.38.0+1.3.281 | MIT OR Apache-2.0 | runner | https://github.com/ash-rs/ash |
| atomic-waker | 1.1.2 | Apache-2.0 OR MIT | other platforms | https://github.com/smol-rs/atomic-waker |
| autocfg | 1.5.1 | Apache-2.0 OR MIT | build or test | https://github.com/cuviper/autocfg |
| bit-set | 0.10.0 | Apache-2.0 OR MIT | runner | https://github.com/contain-rs/bit-set |
| bit-set | 0.8.0 | Apache-2.0 OR MIT | build or test | https://github.com/contain-rs/bit-set |
| bit-vec | 0.8.0 | Apache-2.0 OR MIT | build or test | https://github.com/contain-rs/bit-vec |
| bit-vec | 0.9.1 | Apache-2.0 OR MIT | runner | https://github.com/contain-rs/bit-vec |
| bitflags | 1.3.2 | MIT/Apache-2.0 | other platforms | https://github.com/bitflags/bitflags |
| bitflags | 2.13.2 | MIT OR Apache-2.0 | runner | https://github.com/bitflags/bitflags |
| blake2 | 0.11.0 | MIT OR Apache-2.0 | Studio and tools | https://github.com/RustCrypto/hashes |
| block-buffer | 0.12.3 | MIT OR Apache-2.0 | Studio and tools | https://github.com/RustCrypto/utils |
| block2 | 0.5.1 | MIT | other platforms | https://github.com/madsmtm/objc2 |
| block2 | 0.6.2 | MIT | other platforms | https://github.com/madsmtm/objc2 |
| bstr | 1.14.0 | MIT OR Apache-2.0 | runner | https://github.com/BurntSushi/bstr |
| bumpalo | 3.20.3 | MIT OR Apache-2.0 | other platforms | https://github.com/fitzgen/bumpalo |
| bytemuck | 1.25.2 | Zlib OR Apache-2.0 OR MIT | runner | https://github.com/Lokathor/bytemuck |
| bytemuck_derive | 1.12.1 | Zlib OR Apache-2.0 OR MIT | build or test | https://github.com/Lokathor/bytemuck |
| byteorder | 1.5.0 | Unlicense OR MIT | runner | https://github.com/BurntSushi/byteorder |
| bytes | 1.12.1 | MIT | other platforms | https://github.com/tokio-rs/bytes |
| calloop | 0.13.0 | MIT | other platforms | https://github.com/Smithay/calloop |
| calloop-wayland-source | 0.3.0 | MIT | other platforms | https://github.com/smithay/calloop-wayland-source |
| cc | 1.6.0 | MIT OR Apache-2.0 | build or test | https://github.com/rust-lang/cc-rs |
| cfg-if | 1.0.5 | MIT OR Apache-2.0 | runner | https://github.com/rust-lang/cfg-if |
| cfg_aliases | 0.2.2 | MIT | build or test | https://github.com/katharostech/cfg_aliases |
| chacha20 | 0.10.2 | MIT OR Apache-2.0 | Studio and tools | https://github.com/RustCrypto/stream-ciphers |
| chacha20poly1305 | 0.11.0 | Apache-2.0 OR MIT | Studio and tools | https://github.com/RustCrypto/AEADs |
| cipher | 0.5.3 | MIT OR Apache-2.0 | Studio and tools | https://github.com/RustCrypto/traits |
| clap | 4.6.7 | MIT OR Apache-2.0 | build or test | https://github.com/clap-rs/clap |
| clap_builder | 4.6.7 | MIT OR Apache-2.0 | build or test | https://github.com/clap-rs/clap |
| clap_lex | 1.1.1 | MIT OR Apache-2.0 | build or test | https://github.com/clap-rs/clap |
| clipboard-win | 5.4.3 | BSL-1.0 | runner | https://github.com/DoumanAsh/clipboard-win |
| cmov | 0.5.4 | Apache-2.0 OR MIT | Studio and tools | https://github.com/RustCrypto/utils |
| codespan-reporting | 0.13.1 | Apache-2.0 | runner | https://github.com/brendanzab/codespan |
| combine | 4.6.8 | MIT | other platforms | https://github.com/Marwes/combine |
| concurrent-queue | 2.5.0 | Apache-2.0 OR MIT | other platforms | https://github.com/smol-rs/concurrent-queue |
| condtype | 1.3.0 | MIT OR Apache-2.0 | build or test | https://github.com/nvzqz/condtype |
| core-foundation | 0.9.4 | MIT OR Apache-2.0 | other platforms | https://github.com/servo/core-foundation-rs |
| core-foundation-sys | 0.8.7 | MIT OR Apache-2.0 | other platforms | https://github.com/servo/core-foundation-rs |
| core-graphics | 0.23.2 | MIT OR Apache-2.0 | other platforms | https://github.com/servo/core-foundation-rs |
| core-graphics-types | 0.1.3 | MIT OR Apache-2.0 | other platforms | https://github.com/servo/core-foundation-rs |
| core_maths | 0.1.1 | MIT | runner | https://github.com/robertbastian/core_maths |
| coreaudio-rs | 0.14.2 | MIT/Apache-2.0 | other platforms | https://github.com/RustAudio/coreaudio-rs.git |
| cpal | 0.18.2 | Apache-2.0 | runner | https://github.com/RustAudio/cpal |
| cpufeatures | 0.3.2 | MIT OR Apache-2.0 | Studio and tools | https://github.com/RustCrypto/utils |
| crossbeam-deque | 0.8.8 | MIT OR Apache-2.0 | runner | https://github.com/crossbeam-rs/crossbeam |
| crossbeam-epoch | 0.9.21 | MIT OR Apache-2.0 | runner | https://github.com/crossbeam-rs/crossbeam |
| crossbeam-utils | 0.8.23 | MIT OR Apache-2.0 | runner | https://github.com/crossbeam-rs/crossbeam |
| crunchy | 0.2.4 | MIT | other platforms | https://github.com/eira-fransham/crunchy |
| crypto-common | 0.2.2 | MIT OR Apache-2.0 | Studio and tools | https://github.com/RustCrypto/traits |
| ctutils | 0.4.9 | Apache-2.0 OR MIT | Studio and tools | https://github.com/RustCrypto/utils |
| cursor-icon | 1.2.0 | MIT OR Apache-2.0 OR Zlib | runner | https://github.com/rust-windowing/cursor-icon |
| curve25519-dalek | 5.1.0 | BSD-3-Clause | Studio and tools | https://github.com/dalek-cryptography/curve25519-dalek/tree/main/curve25519-dalek |
| curve25519-dalek-derive | 0.1.1 | MIT/Apache-2.0 | build or test | https://github.com/dalek-cryptography/curve25519-dalek |
| dasp_sample | 0.11.0 | MIT OR Apache-2.0 | runner | https://github.com/rustaudio/sample.git |
| digest | 0.11.3 | MIT OR Apache-2.0 | Studio and tools | https://github.com/RustCrypto/traits |
| dispatch | 0.2.0 | MIT | other platforms | http://github.com/SSheldon/rust-dispatch |
| dispatch2 | 0.3.1 | Zlib OR Apache-2.0 OR MIT | other platforms | https://github.com/madsmtm/objc2 |
| displaydoc | 0.2.7 | MIT OR Apache-2.0 | build or test | https://github.com/yaahc/displaydoc |
| divan | 0.1.21 | MIT OR Apache-2.0 | build or test | https://github.com/nvzqz/divan |
| divan-macros | 0.1.21 | MIT OR Apache-2.0 | build or test | https://github.com/nvzqz/divan |
| dlib | 0.5.3 | MIT | other platforms | https://github.com/elinorbgr/dlib |
| document-features | 0.2.12 | MIT OR Apache-2.0 | build or test | https://github.com/slint-ui/document-features |
| downcast-rs | 1.2.1 | MIT/Apache-2.0 | other platforms | https://github.com/marcianx/downcast-rs |
| downcast-rs | 2.0.2 | MIT OR Apache-2.0 | runner | https://github.com/marcianx/downcast-rs |
| dpi | 0.1.2 | Apache-2.0 AND MIT | runner | https://github.com/rust-windowing/winit |
| either | 1.18.0 | MIT OR Apache-2.0 | runner | https://github.com/rayon-rs/either |
| ena | 0.14.4 | MIT OR Apache-2.0 | runner | https://github.com/rust-lang/ena |
| equivalent | 1.0.2 | Apache-2.0 OR MIT | runner | https://github.com/indexmap-rs/equivalent |
| errno | 0.3.14 | MIT OR Apache-2.0 | other platforms | https://github.com/lambda-fairy/rust-errno |
| error-code | 3.4.0 | BSL-1.0 | runner | https://github.com/DoumanAsh/error-code |
| fastrand | 2.5.0 | Apache-2.0 OR MIT | build or test | https://github.com/smol-rs/fastrand |
| fiat-crypto | 0.3.0 | MIT OR Apache-2.0 OR BSD-1-Clause | other platforms | https://github.com/mit-plv/fiat-crypto |
| find-msvc-tools | 0.1.14 | MIT OR Apache-2.0 | build or test | https://github.com/rust-lang/cc-rs |
| fnv | 1.0.7 | Apache-2.0 / MIT | runner | https://github.com/servo/rust-fnv |
| foldhash | 0.2.0 | Zlib | runner | https://github.com/orlp/foldhash |
| font-types | 0.12.7 | MIT OR Apache-2.0 | runner | https://github.com/googlefonts/fontations |
| fontique | 0.12.0 | Apache-2.0 OR MIT | runner | https://github.com/linebender/parley |
| foreign-types | 0.5.0 | MIT/Apache-2.0 | other platforms | https://github.com/sfackler/foreign-types |
| foreign-types-macros | 0.2.4 | MIT/Apache-2.0 | other platforms | https://github.com/sfackler/foreign-types |
| foreign-types-shared | 0.3.1 | MIT/Apache-2.0 | other platforms | https://github.com/sfackler/foreign-types |
| futures-core | 0.3.34 | MIT OR Apache-2.0 | other platforms | https://github.com/rust-lang/futures-rs |
| futures-task | 0.3.34 | MIT OR Apache-2.0 | other platforms | https://github.com/rust-lang/futures-rs |
| futures-util | 0.3.34 | MIT OR Apache-2.0 | other platforms | https://github.com/rust-lang/futures-rs |
| gethostname | 1.1.0 | Apache-2.0 | other platforms | https://codeberg.org/swsnr/gethostname.rs.git |
| getrandom | 0.3.4 | MIT OR Apache-2.0 | build or test | https://github.com/rust-random/getrandom |
| getrandom | 0.4.3 | MIT OR Apache-2.0 | Studio and tools | https://github.com/rust-random/getrandom |
| gilrs | 0.11.2 | Apache-2.0/MIT | runner | https://gitlab.com/gilrs-project/gilrs |
| gilrs-core | 0.6.8 | Apache-2.0/MIT | runner | https://gitlab.com/gilrs-project/gilrs |
| glam | 0.30.10 | MIT OR Apache-2.0 | runner | https://github.com/bitshifter/glam-rs |
| glam | 0.31.1 | MIT OR Apache-2.0 | runner | https://github.com/bitshifter/glam-rs |
| glam | 0.32.1 | MIT OR Apache-2.0 | runner | https://github.com/bitshifter/glam-rs |
| glam | 0.33.12 | MIT OR Apache-2.0 | runner | https://github.com/bitshifter/glam-rs |
| glamx | 0.3.1 | MIT OR Apache-2.0 | runner | https://github.com/dimforge/glamx |
| gpu-allocator | 0.28.0 | MIT OR Apache-2.0 | runner | https://github.com/Traverse-Research/gpu-allocator |
| half | 2.7.1 | MIT OR Apache-2.0 | runner | https://github.com/VoidStarKat/half-rs |
| harfrust | 0.12.0 | MIT | runner | https://github.com/harfbuzz/harfrust |
| hash32 | 0.3.1 | MIT OR Apache-2.0 | runner | https://github.com/japaric/hash32 |
| hashbrown | 0.16.1 | MIT OR Apache-2.0 | runner | https://github.com/rust-lang/hashbrown |
| hashbrown | 0.17.1 | MIT OR Apache-2.0 | runner | https://github.com/rust-lang/hashbrown |
| heapless | 0.8.0 | MIT OR Apache-2.0 | runner | https://github.com/rust-embedded/heapless |
| hermit-abi | 0.5.3 | MIT OR Apache-2.0 | other platforms | https://github.com/hermit-os/hermit-rs |
| hybrid-array | 0.4.16 | MIT OR Apache-2.0 | Studio and tools | https://github.com/RustCrypto/hybrid-array |
| icu_collections | 2.4.0 | Unicode-3.0 | runner | https://github.com/unicode-org/icu4x |
| icu_locale_core | 2.4.0 | Unicode-3.0 | runner | https://github.com/unicode-org/icu4x |
| icu_locale_fallback | 2.4.0 | Unicode-3.0 | runner | https://github.com/unicode-org/icu4x |
| icu_locale_fallback_data | 2.4.0 | Unicode-3.0 | runner | https://github.com/unicode-org/icu4x |
| icu_normalizer | 2.4.0 | Unicode-3.0 | runner | https://github.com/unicode-org/icu4x |
| icu_normalizer_data | 2.4.0 | Unicode-3.0 | runner | https://github.com/unicode-org/icu4x |
| icu_properties | 2.4.0 | Unicode-3.0 | runner | https://github.com/unicode-org/icu4x |
| icu_properties_data | 2.4.0 | Unicode-3.0 | runner | https://github.com/unicode-org/icu4x |
| icu_provider | 2.4.0 | Unicode-3.0 | runner | https://github.com/unicode-org/icu4x |
| icu_segmenter | 2.4.0 | Unicode-3.0 | runner | https://github.com/unicode-org/icu4x |
| icu_segmenter_data | 2.4.0 | Unicode-3.0 | runner | https://github.com/unicode-org/icu4x |
| indexmap | 2.14.2 | Apache-2.0 OR MIT | runner | https://github.com/indexmap-rs/indexmap |
| inotify | 0.11.5 | ISC | other platforms | https://github.com/hannobraun/inotify-rs |
| inotify-sys | 0.1.8 | ISC | other platforms | https://github.com/hannobraun/inotify-sys |
| inout | 0.2.6 | MIT OR Apache-2.0 | Studio and tools | https://github.com/RustCrypto/utils |
| jni | 0.22.4 | MIT OR Apache-2.0 | other platforms | https://github.com/jni-rs/jni-rs |
| jni-macros | 0.22.4 | MIT OR Apache-2.0 | other platforms | https://github.com/jni-rs/jni-rs |
| jni-sys | 0.3.1 | MIT OR Apache-2.0 | other platforms | https://github.com/jni-rs/jni-sys |
| jni-sys | 0.4.1 | MIT OR Apache-2.0 | other platforms | https://github.com/jni-rs/jni-sys |
| jni-sys-macros | 0.4.1 | MIT OR Apache-2.0 | other platforms | https://github.com/jni-rs/jni-sys |
| jobserver | 0.1.35 | MIT OR Apache-2.0 | build or test | https://github.com/rust-lang/jobserver-rs |
| js-sys | 0.3.106 | MIT OR Apache-2.0 | other platforms | https://github.com/wasm-bindgen/wasm-bindgen/tree/master/crates/js-sys |
| lewton | 0.10.2 | MIT OR Apache-2.0 | build or test | https://github.com/RustAudio/lewton |
| libc | 0.2.190 | MIT OR Apache-2.0 | runner | https://github.com/rust-lang/libc |
| libloading | 0.8.9 | ISC | runner | https://github.com/nagisa/rust_libloading/ |
| libm | 0.2.16 | MIT | runner | https://github.com/rust-lang/compiler-builtins |
| libredox | 0.1.25 | MIT | other platforms | https://gitlab.redox-os.org/redox-os/libredox.git |
| libudev-sys | 0.1.4 | MIT | other platforms | https://github.com/dcuddeback/libudev-sys |
| linebender_resource_handle | 0.1.1 | Apache-2.0 OR MIT | runner | https://github.com/linebender/raw_resource_handle |
| linux-raw-sys | 0.12.1 | Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT | other platforms | https://github.com/sunfishcode/linux-raw-sys |
| linux-raw-sys | 0.4.15 | Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT | other platforms | https://github.com/sunfishcode/linux-raw-sys |
| litemap | 0.8.3 | Unicode-3.0 | runner | https://github.com/unicode-org/icu4x |
| litrs | 1.0.0 | MIT OR Apache-2.0 | build or test | https://github.com/LukasKalbertodt/litrs |
| lock_api | 0.4.14 | MIT OR Apache-2.0 | runner | https://github.com/Amanieu/parking_lot |
| log | 0.4.34 | MIT OR Apache-2.0 | runner | https://github.com/rust-lang/log |
| lua-src | 551.1.1 | MIT | build or test | https://github.com/mlua-rs/lua-src-rs |
| luajit-src | 210.7.5+63c8f1a | MIT | build or test | https://github.com/mlua-rs/luajit-src-rs |
| mach2 | 0.6.0 | BSD-2-Clause OR MIT OR Apache-2.0 | other platforms | https://github.com/JohnTitor/mach2 |
| matrixmultiply | 0.3.11 | MIT/Apache-2.0 | runner | https://github.com/bluss/matrixmultiply/ |
| maybe-dangling | 0.1.2 | Zlib OR MIT OR Apache-2.0 | runner | https://github.com/danielhenrymantilla/maybe-dangling.rs |
| memchr | 2.8.3 | Unlicense OR MIT | runner | https://github.com/BurntSushi/memchr |
| memmap2 | 0.9.11 | MIT OR Apache-2.0 | runner | https://github.com/RazrFalcon/memmap2-rs |
| mlua | 0.12.3 | MIT | runner | https://github.com/mlua-rs/mlua |
| mlua-sys | 0.14.0 | MIT | runner | https://github.com/mlua-rs/mlua |
| naga | 30.0.2 | MIT OR Apache-2.0 | runner | https://github.com/gfx-rs/wgpu |
| naga-types | 30.0.2 | MIT OR Apache-2.0 | runner | https://github.com/gfx-rs/wgpu |
| nalgebra | 0.35.0 | Apache-2.0 | runner | https://github.com/dimforge/nalgebra |
| nalgebra-macros | 0.3.0 | Apache-2.0 | build or test | https://github.com/dimforge/nalgebra |
| ndk | 0.9.0 | MIT OR Apache-2.0 | other platforms | https://github.com/rust-mobile/ndk |
| ndk-context | 0.1.1 | MIT OR Apache-2.0 | other platforms | https://github.com/rust-windowing/android-ndk-rs |
| ndk-sys | 0.6.0+11769913 | MIT OR Apache-2.0 | other platforms | https://github.com/rust-mobile/ndk |
| nix | 0.31.3 | MIT | other platforms | https://github.com/nix-rust/nix |
| num-bigint | 0.4.8 | MIT OR Apache-2.0 | runner | https://github.com/rust-num/num-bigint |
| num-complex | 0.4.6 | MIT OR Apache-2.0 | runner | https://github.com/rust-num/num-complex |
| num-derive | 0.4.2 | MIT OR Apache-2.0 | other platforms | https://github.com/rust-num/num-derive |
| num-derive | 0.5.1 | MIT OR Apache-2.0 | build or test | https://github.com/rust-num/num-derive |
| num-integer | 0.1.47 | MIT OR Apache-2.0 | runner | https://github.com/rust-num/num-integer |
| num-rational | 0.4.2 | MIT OR Apache-2.0 | runner | https://github.com/rust-num/num-rational |
| num-traits | 0.2.19 | MIT OR Apache-2.0 | runner | https://github.com/rust-num/num-traits |
| num_enum | 0.7.6 | BSD-3-Clause OR MIT OR Apache-2.0 | other platforms | https://github.com/illicitonion/num_enum |
| num_enum_derive | 0.7.6 | BSD-3-Clause OR MIT OR Apache-2.0 | other platforms | https://github.com/illicitonion/num_enum |
| objc-sys | 0.3.5 | MIT | other platforms | https://github.com/madsmtm/objc2 |
| objc2 | 0.5.2 | MIT | other platforms | https://github.com/madsmtm/objc2 |
| objc2 | 0.6.5 | MIT | other platforms | https://github.com/madsmtm/objc2 |
| objc2-app-kit | 0.2.2 | MIT | other platforms | https://github.com/madsmtm/objc2 |
| objc2-app-kit | 0.3.2 | Zlib OR Apache-2.0 OR MIT | other platforms | https://github.com/madsmtm/objc2 |
| objc2-audio-toolbox | 0.3.2 | Zlib OR Apache-2.0 OR MIT | other platforms | https://github.com/madsmtm/objc2 |
| objc2-avf-audio | 0.3.2 | Zlib OR Apache-2.0 OR MIT | other platforms | https://github.com/madsmtm/objc2 |
| objc2-cloud-kit | 0.2.2 | MIT | other platforms | https://github.com/madsmtm/objc2 |
| objc2-contacts | 0.2.2 | MIT | other platforms | https://github.com/madsmtm/objc2 |
| objc2-core-audio | 0.3.2 | Zlib OR Apache-2.0 OR MIT | other platforms | https://github.com/madsmtm/objc2 |
| objc2-core-audio-types | 0.3.2 | Zlib OR Apache-2.0 OR MIT | other platforms | https://github.com/madsmtm/objc2 |
| objc2-core-data | 0.2.2 | MIT | other platforms | https://github.com/madsmtm/objc2 |
| objc2-core-foundation | 0.3.2 | Zlib OR Apache-2.0 OR MIT | other platforms | https://github.com/madsmtm/objc2 |
| objc2-core-graphics | 0.3.2 | Zlib OR Apache-2.0 OR MIT | other platforms | https://github.com/madsmtm/objc2 |
| objc2-core-image | 0.2.2 | MIT | other platforms | https://github.com/madsmtm/objc2 |
| objc2-core-location | 0.2.2 | MIT | other platforms | https://github.com/madsmtm/objc2 |
| objc2-core-text | 0.3.2 | Zlib OR Apache-2.0 OR MIT | other platforms | https://github.com/madsmtm/objc2 |
| objc2-encode | 4.1.0 | MIT | other platforms | https://github.com/madsmtm/objc2 |
| objc2-foundation | 0.2.2 | MIT | other platforms | https://github.com/madsmtm/objc2 |
| objc2-foundation | 0.3.2 | MIT | other platforms | https://github.com/madsmtm/objc2 |
| objc2-io-kit | 0.3.2 | Zlib OR Apache-2.0 OR MIT | other platforms | https://github.com/madsmtm/objc2 |
| objc2-io-surface | 0.3.2 | Zlib OR Apache-2.0 OR MIT | other platforms | https://github.com/madsmtm/objc2 |
| objc2-link-presentation | 0.2.2 | MIT | other platforms | https://github.com/madsmtm/objc2 |
| objc2-metal | 0.2.2 | MIT | other platforms | https://github.com/madsmtm/objc2 |
| objc2-metal | 0.3.2 | Zlib OR Apache-2.0 OR MIT | other platforms | https://github.com/madsmtm/objc2 |
| objc2-quartz-core | 0.2.2 | MIT | other platforms | https://github.com/madsmtm/objc2 |
| objc2-quartz-core | 0.3.2 | Zlib OR Apache-2.0 OR MIT | other platforms | https://github.com/madsmtm/objc2 |
| objc2-symbols | 0.2.2 | MIT | other platforms | https://github.com/madsmtm/objc2 |
| objc2-ui-kit | 0.2.2 | MIT | other platforms | https://github.com/madsmtm/objc2 |
| objc2-uniform-type-identifiers | 0.2.2 | MIT | other platforms | https://github.com/madsmtm/objc2 |
| objc2-uniform-type-identifiers | 0.3.2 | Zlib OR Apache-2.0 OR MIT | other platforms | https://github.com/madsmtm/objc2 |
| objc2-user-notifications | 0.2.2 | MIT | other platforms | https://github.com/madsmtm/objc2 |
| once_cell | 1.21.4 | MIT OR Apache-2.0 | runner | https://github.com/matklad/once_cell |
| orbclient | 0.3.55 | MIT | other platforms | https://gitlab.redox-os.org/redox-os/orbclient |
| ordered-float | 5.5.0 | MIT | runner | https://github.com/reem/rust-ordered-float |
| owned_ttf_parser | 0.25.3 | Apache-2.0 | other platforms | https://github.com/alexheretic/owned-ttf-parser |
| parking_lot | 0.12.5 | MIT OR Apache-2.0 | runner | https://github.com/Amanieu/parking_lot |
| parking_lot_core | 0.9.12 | MIT OR Apache-2.0 | runner | https://github.com/Amanieu/parking_lot |
| parlance | 0.1.1 | Apache-2.0 OR MIT | runner | https://github.com/linebender/parley |
| parley | 0.12.0 | Apache-2.0 OR MIT | runner | https://github.com/linebender/parley |
| parley_data | 0.12.0 | Apache-2.0 OR MIT | runner | https://github.com/linebender/parley |
| parley_emoji | 0.12.0 | MIT | runner | https://github.com/linebender/parley |
| parley_engine | 0.12.0 | Apache-2.0 OR MIT | runner | https://github.com/linebender/parley |
| parry3d | 0.31.1 | Apache-2.0 | optional feature | https://github.com/dimforge/parry |
| parry3d-f64 | 0.31.1 | Apache-2.0 | runner | https://github.com/dimforge/parry |
| percent-encoding | 2.3.2 | MIT OR Apache-2.0 | other platforms | https://github.com/servo/rust-url/ |
| pin-project | 1.1.13 | Apache-2.0 OR MIT | other platforms | https://github.com/taiki-e/pin-project |
| pin-project-internal | 1.1.13 | Apache-2.0 OR MIT | other platforms | https://github.com/taiki-e/pin-project |
| pin-project-lite | 0.2.19 | Apache-2.0 OR MIT | runner | https://github.com/taiki-e/pin-project-lite |
| pkg-config | 0.3.34 | MIT OR Apache-2.0 | build or test | https://github.com/rust-lang/pkg-config-rs |
| plain | 0.2.3 | MIT/Apache-2.0 | other platforms | https://github.com/randomites/plain |
| polling | 3.11.0 | Apache-2.0 OR MIT | other platforms | https://github.com/smol-rs/polling |
| pollster | 1.0.1 | Apache-2.0/MIT | runner | https://github.com/zesterer/pollster |
| poly1305 | 0.9.1 | Apache-2.0 OR MIT | Studio and tools | https://github.com/RustCrypto/universal-hashes |
| portable-atomic | 1.15.0 | Apache-2.0 OR MIT | other platforms | https://github.com/taiki-e/portable-atomic |
| portable-atomic-util | 0.2.8 | Apache-2.0 OR MIT | other platforms | https://github.com/taiki-e/portable-atomic-util |
| potential_utf | 0.1.6 | Unicode-3.0 | runner | https://github.com/unicode-org/icu4x |
| ppv-lite86 | 0.2.21 | MIT OR Apache-2.0 | build or test | https://github.com/cryptocorrosion/cryptocorrosion |
| presser | 0.3.1 | MIT OR Apache-2.0 | runner | https://github.com/EmbarkStudios/presser |
| proc-macro-crate | 3.5.0 | MIT OR Apache-2.0 | other platforms | https://github.com/bkchr/proc-macro-crate |
| proc-macro2 | 1.0.107 | MIT OR Apache-2.0 | build or test | https://github.com/dtolnay/proc-macro2 |
| profiling | 1.0.18 | MIT OR Apache-2.0 | runner | https://github.com/aclysma/profiling |
| profiling-procmacros | 1.0.18 | MIT OR Apache-2.0 | build or test | https://github.com/aclysma/profiling |
| proptest | 1.11.0 | MIT OR Apache-2.0 | build or test | https://github.com/proptest-rs/proptest |
| quick-error | 1.2.3 | MIT/Apache-2.0 | build or test | http://github.com/tailhook/quick-error |
| quick-xml | 0.41.0 | MIT | other platforms | https://github.com/tafia/quick-xml |
| quote | 1.0.47 | MIT OR Apache-2.0 | build or test | https://github.com/dtolnay/quote |
| r-efi | 5.3.0 | MIT OR Apache-2.0 OR LGPL-2.1-or-later | other platforms | https://github.com/r-efi/r-efi |
| r-efi | 6.0.0 | MIT OR Apache-2.0 OR LGPL-2.1-or-later | other platforms | https://github.com/r-efi/r-efi |
| rand | 0.9.5 | MIT OR Apache-2.0 | build or test | https://github.com/rust-random/rand |
| rand_chacha | 0.9.0 | MIT OR Apache-2.0 | build or test | https://github.com/rust-random/rand |
| rand_core | 0.9.5 | MIT OR Apache-2.0 | build or test | https://github.com/rust-random/rand |
| rand_xorshift | 0.4.0 | MIT OR Apache-2.0 | build or test | https://github.com/rust-random/rngs |
| range-alloc | 0.1.5 | MIT OR Apache-2.0 | runner | https://github.com/gfx-rs/range-alloc |
| rapier3d | 0.36.1 | Apache-2.0 | optional feature | https://github.com/dimforge/rapier |
| rapier3d-f64 | 0.36.1 | Apache-2.0 | runner | https://github.com/dimforge/rapier |
| raw-window-handle | 0.6.2 | MIT OR Apache-2.0 OR Zlib | runner | https://github.com/rust-windowing/raw-window-handle |
| raw-window-metal | 1.1.0 | MIT OR Apache-2.0 | other platforms | https://github.com/rust-windowing/raw-window-metal |
| rawpointer | 0.2.1 | MIT/Apache-2.0 | runner | https://github.com/bluss/rawpointer/ |
| rayon | 1.12.0 | MIT OR Apache-2.0 | runner | https://github.com/rayon-rs/rayon |
| rayon-core | 1.13.0 | MIT OR Apache-2.0 | runner | https://github.com/rayon-rs/rayon |
| read-fonts | 0.41.0 | MIT OR Apache-2.0 | runner | https://github.com/googlefonts/fontations |
| redox_syscall | 0.4.1 | MIT | other platforms | https://gitlab.redox-os.org/redox-os/syscall |
| redox_syscall | 0.5.18 | MIT | other platforms | https://gitlab.redox-os.org/redox-os/syscall |
| redox_syscall | 0.9.4 | MIT | other platforms | https://gitlab.redox-os.org/redox-os/kernel |
| regex-lite | 0.1.9 | MIT OR Apache-2.0 | build or test | https://github.com/rust-lang/regex |
| regex-syntax | 0.8.11 | MIT OR Apache-2.0 | build or test | https://github.com/rust-lang/regex |
| renderdoc-sys | 1.1.0 | MIT OR Apache-2.0 | runner | https://github.com/ebkalderon/renderdoc-rs |
| rfd | 0.18.0 | MIT | runner | https://github.com/PolyMeilex/rfd |
| robust | 1.2.0 | MIT OR Apache-2.0 | runner | https://github.com/georust/robust |
| roxmltree | 0.21.2 | MIT OR Apache-2.0 | other platforms | https://github.com/RazrFalcon/roxmltree |
| rstar | 0.13.1 | MIT OR Apache-2.0 | runner | https://github.com/georust/rstar |
| rustc-hash | 1.1.0 | Apache-2.0/MIT | runner | https://github.com/rust-lang-nursery/rustc-hash |
| rustc-hash | 2.1.3 | Apache-2.0 OR MIT | runner | https://github.com/rust-lang/rustc-hash |
| rustc_version | 0.4.1 | MIT OR Apache-2.0 | build or test | https://github.com/djc/rustc-version-rs |
| rustix | 0.38.44 | Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT | other platforms | https://github.com/bytecodealliance/rustix |
| rustix | 1.1.6 | Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT | other platforms | https://github.com/bytecodealliance/rustix |
| rustversion | 1.0.23 | MIT OR Apache-2.0 | other platforms | https://github.com/dtolnay/rustversion |
| rusty-fork | 0.3.1 | MIT/Apache-2.0 | build or test | https://github.com/altsysrq/rusty-fork |
| safe_arch | 1.2.0 | Zlib OR Apache-2.0 OR MIT | runner | https://github.com/Lokathor/safe_arch |
| same-file | 1.0.6 | Unlicense/MIT | other platforms | https://github.com/BurntSushi/same-file |
| scoped-tls | 1.0.1 | MIT/Apache-2.0 | other platforms | https://github.com/alexcrichton/scoped-tls |
| scopeguard | 1.2.0 | MIT OR Apache-2.0 | runner | https://github.com/bluss/scopeguard |
| sctk-adwaita | 0.10.1 | MIT | other platforms | https://github.com/PolyMeilex/sctk-adwaita |
| semver | 1.0.28 | MIT OR Apache-2.0 | build or test | https://github.com/dtolnay/semver |
| serde | 1.0.230 | MIT OR Apache-2.0 | runner | https://github.com/serde-rs/serde |
| serde_arrays | 0.2.0 | MIT OR Apache-2.0 | runner | https://github.com/Kromey/serde_arrays |
| serde_core | 1.0.230 | MIT OR Apache-2.0 | runner | https://github.com/serde-rs/serde |
| serde_derive | 1.0.230 | MIT OR Apache-2.0 | build or test | https://github.com/serde-rs/serde |
| shlex | 2.0.1 | MIT OR Apache-2.0 | build or test | https://github.com/comex/rust-shlex |
| simba | 0.10.2 | Apache-2.0 | runner | https://github.com/dimforge/simba |
| simd_cesu8 | 1.2.0 | Apache-2.0 OR MIT | other platforms | https://github.com/seancroach/simd_cesu8 |
| simdutf8 | 0.1.5 | MIT OR Apache-2.0 | other platforms | https://github.com/rusticstuff/simdutf8 |
| skrifa | 0.44.0 | MIT OR Apache-2.0 | runner | https://github.com/googlefonts/fontations |
| slab | 0.4.12 | MIT | runner | https://github.com/tokio-rs/slab |
| slotmap | 1.1.1 | Zlib | runner | https://github.com/orlp/slotmap |
| smallvec | 1.16.2 | MIT OR Apache-2.0 | runner | https://github.com/servo/rust-smallvec |
| smithay-client-toolkit | 0.19.2 | MIT | other platforms | https://github.com/smithay/client-toolkit |
| smol_str | 0.2.2 | MIT OR Apache-2.0 | runner | https://github.com/rust-analyzer/smol_str |
| snow | 0.10.3 | Apache-2.0 OR MIT | Studio and tools | https://github.com/mcginty/snow |
| spade | 2.15.1 | MIT OR Apache-2.0 | runner | https://github.com/Stoeoef/spade |
| spirv | 0.4.0+sdk-1.4.341.0 | Apache-2.0 | runner | https://github.com/gfx-rs/rspirv |
| stable_deref_trait | 1.2.1 | MIT OR Apache-2.0 | runner | https://github.com/storyyeller/stable_deref_trait |
| static_assertions | 1.1.0 | MIT OR Apache-2.0 | runner | https://github.com/nvzqz/static-assertions-rs |
| strict-num | 0.1.1 | MIT | other platforms | https://github.com/RazrFalcon/strict-num |
| subtle | 2.6.1 | BSD-3-Clause | Studio and tools | https://github.com/dalek-cryptography/subtle |
| syn | 2.0.119 | MIT OR Apache-2.0 | build or test | https://github.com/dtolnay/syn |
| syn | 3.0.6 | MIT OR Apache-2.0 | build or test | https://github.com/dtolnay/syn |
| synstructure | 0.14.0 | MIT | build or test | https://github.com/mystor/synstructure |
| taffy | 0.15.1 | MIT | runner | https://github.com/DioxusLabs/taffy |
| tempfile | 3.27.0 | MIT OR Apache-2.0 | build or test | https://github.com/Stebalien/tempfile |
| terminal_size | 0.4.4 | MIT OR Apache-2.0 | build or test | https://github.com/eminence/terminal-size |
| thiserror | 1.0.69 | MIT OR Apache-2.0 | other platforms | https://github.com/dtolnay/thiserror |
| thiserror | 2.0.21 | MIT OR Apache-2.0 | runner | https://github.com/dtolnay/thiserror |
| thiserror-impl | 1.0.69 | MIT OR Apache-2.0 | other platforms | https://github.com/dtolnay/thiserror |
| thiserror-impl | 2.0.21 | MIT OR Apache-2.0 | build or test | https://github.com/dtolnay/thiserror |
| tiny-skia | 0.11.4 | BSD-3-Clause | other platforms | https://github.com/RazrFalcon/tiny-skia |
| tiny-skia-path | 0.11.4 | BSD-3-Clause | other platforms | https://github.com/RazrFalcon/tiny-skia/tree/master/path |
| tinystr | 0.8.5 | Unicode-3.0 | runner | https://github.com/unicode-org/icu4x |
| tinyvec | 1.13.3 | Zlib OR Apache-2.0 OR MIT | build or test | https://github.com/Lokathor/tinyvec |
| tokio | 1.53.3 | MIT | other platforms | https://github.com/tokio-rs/tokio |
| toml_datetime | 1.1.1+spec-1.1.0 | MIT OR Apache-2.0 | other platforms | https://github.com/toml-rs/toml |
| toml_edit | 0.25.15+spec-1.1.0 | MIT OR Apache-2.0 | other platforms | https://github.com/toml-rs/toml |
| toml_parser | 1.1.3+spec-1.1.0 | MIT OR Apache-2.0 | other platforms | https://github.com/toml-rs/toml |
| tracing | 0.1.44 | MIT | runner | https://github.com/tokio-rs/tracing |
| tracing-core | 0.1.36 | MIT | runner | https://github.com/tokio-rs/tracing |
| ttf-parser | 0.25.1 | MIT OR Apache-2.0 | other platforms | https://github.com/harfbuzz/ttf-parser |
| typenum | 1.20.1 | MIT OR Apache-2.0 | runner | https://github.com/paholg/typenum |
| unarray | 0.1.4 | MIT OR Apache-2.0 | build or test | https://github.com/cameron1024/unarray |
| unicode-ident | 1.0.26 | (MIT OR Apache-2.0) AND Unicode-3.0 | runner | https://github.com/dtolnay/unicode-ident |
| unicode-segmentation | 1.13.3 | MIT OR Apache-2.0 | runner | https://github.com/unicode-rs/unicode-segmentation |
| unicode-width | 0.2.2 | MIT OR Apache-2.0 | runner | https://github.com/unicode-rs/unicode-width |
| universal-hash | 0.6.1 | MIT OR Apache-2.0 | Studio and tools | https://github.com/RustCrypto/traits |
| utf8_iter | 1.1.0 | Apache-2.0 OR MIT | runner | https://github.com/hsivonen/utf8_iter |
| utf_types | 1.0.0 | Apache-2.0 OR MIT | runner | https://github.com/hsivonen/utf_types |
| uuid | 1.27.0 | Apache-2.0 OR MIT | runner | https://github.com/uuid-rs/uuid |
| vec_map | 0.8.2 | MIT/Apache-2.0 | runner | https://github.com/contain-rs/vec-map |
| version_check | 0.9.5 | MIT/Apache-2.0 | build or test | https://github.com/SergioBenitez/version_check |
| wait-timeout | 0.2.1 | MIT/Apache-2.0 | build or test | https://github.com/alexcrichton/wait-timeout |
| walkdir | 2.5.0 | Unlicense/MIT | other platforms | https://github.com/BurntSushi/walkdir |
| wasip2 | 1.0.4+wasi-0.2.12 | Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT | other platforms | https://github.com/bytecodealliance/wasi-rs |
| wasm-bindgen | 0.2.129 | MIT OR Apache-2.0 | other platforms | https://github.com/wasm-bindgen/wasm-bindgen |
| wasm-bindgen-futures | 0.4.79 | MIT OR Apache-2.0 | other platforms | https://github.com/wasm-bindgen/wasm-bindgen/tree/master/crates/futures |
| wasm-bindgen-macro | 0.2.129 | MIT OR Apache-2.0 | other platforms | https://github.com/wasm-bindgen/wasm-bindgen/tree/master/crates/macro |
| wasm-bindgen-macro-support | 0.2.129 | MIT OR Apache-2.0 | other platforms | https://github.com/wasm-bindgen/wasm-bindgen/tree/main/crates/macro-support |
| wasm-bindgen-shared | 0.2.129 | MIT OR Apache-2.0 | other platforms | https://github.com/wasm-bindgen/wasm-bindgen/tree/master/crates/shared |
| wayland-backend | 0.3.17 | MIT | other platforms | https://github.com/smithay/wayland-rs |
| wayland-client | 0.31.15 | MIT | other platforms | https://github.com/smithay/wayland-rs |
| wayland-csd-frame | 0.3.0 | MIT | other platforms | https://github.com/rust-windowing/wayland-csd-frame |
| wayland-cursor | 0.31.14 | MIT | other platforms | https://github.com/smithay/wayland-rs |
| wayland-protocols | 0.32.13 | MIT | other platforms | https://github.com/smithay/wayland-rs |
| wayland-protocols-plasma | 0.3.12 | MIT | other platforms | https://github.com/smithay/wayland-rs |
| wayland-protocols-wlr | 0.3.12 | MIT | other platforms | https://github.com/smithay/wayland-rs |
| wayland-scanner | 0.31.11 | MIT | other platforms | https://github.com/smithay/wayland-rs |
| wayland-sys | 0.31.11 | MIT | other platforms | https://github.com/smithay/wayland-rs |
| web-sys | 0.3.106 | MIT OR Apache-2.0 | other platforms | https://github.com/wasm-bindgen/wasm-bindgen/tree/master/crates/web-sys |
| web-time | 1.1.0 | MIT OR Apache-2.0 | other platforms | https://github.com/daxpedda/web-time |
| wgpu | 30.0.2 | MIT OR Apache-2.0 | runner | https://github.com/gfx-rs/wgpu |
| wgpu-core | 30.0.2 | MIT OR Apache-2.0 | runner | https://github.com/gfx-rs/wgpu |
| wgpu-core-deps-apple | 30.0.2 | MIT OR Apache-2.0 | other platforms | https://github.com/gfx-rs/wgpu |
| wgpu-core-deps-windows-linux-android | 30.0.2 | MIT OR Apache-2.0 | runner | https://github.com/gfx-rs/wgpu |
| wgpu-hal | 30.0.2 | MIT OR Apache-2.0 | runner | https://github.com/gfx-rs/wgpu |
| wgpu-naga-bridge | 30.0.2 | MIT OR Apache-2.0 | runner | https://github.com/gfx-rs/wgpu |
| wgpu-types | 30.0.2 | MIT OR Apache-2.0 | runner | https://github.com/gfx-rs/wgpu |
| which | 8.0.6 | MIT | build or test | https://github.com/harryfei/which-rs.git |
| wide | 1.7.1 | Zlib OR Apache-2.0 OR MIT | runner | https://github.com/Lokathor/wide |
| winapi-util | 0.1.11 | Unlicense OR MIT | other platforms | https://github.com/BurntSushi/winapi-util |
| windows | 0.62.2 | MIT OR Apache-2.0 | runner | https://github.com/microsoft/windows-rs |
| windows-collections | 0.3.2 | MIT OR Apache-2.0 | runner | https://github.com/microsoft/windows-rs |
| windows-core | 0.62.2 | MIT OR Apache-2.0 | runner | https://github.com/microsoft/windows-rs |
| windows-future | 0.3.2 | MIT OR Apache-2.0 | runner | https://github.com/microsoft/windows-rs |
| windows-implement | 0.60.2 | MIT OR Apache-2.0 | build or test | https://github.com/microsoft/windows-rs |
| windows-interface | 0.59.3 | MIT OR Apache-2.0 | build or test | https://github.com/microsoft/windows-rs |
| windows-link | 0.2.1 | MIT OR Apache-2.0 | runner | https://github.com/microsoft/windows-rs |
| windows-numerics | 0.3.1 | MIT OR Apache-2.0 | runner | https://github.com/microsoft/windows-rs |
| windows-result | 0.4.1 | MIT OR Apache-2.0 | runner | https://github.com/microsoft/windows-rs |
| windows-strings | 0.5.1 | MIT OR Apache-2.0 | runner | https://github.com/microsoft/windows-rs |
| windows-sys | 0.52.0 | MIT OR Apache-2.0 | runner | https://github.com/microsoft/windows-rs |
| windows-sys | 0.59.0 | MIT OR Apache-2.0 | other platforms | https://github.com/microsoft/windows-rs |
| windows-sys | 0.61.2 | MIT OR Apache-2.0 | runner | https://github.com/microsoft/windows-rs |
| windows-targets | 0.52.6 | MIT OR Apache-2.0 | runner | https://github.com/microsoft/windows-rs |
| windows-threading | 0.2.1 | MIT OR Apache-2.0 | runner | https://github.com/microsoft/windows-rs |
| windows_aarch64_gnullvm | 0.52.6 | MIT OR Apache-2.0 | other platforms | https://github.com/microsoft/windows-rs |
| windows_aarch64_msvc | 0.52.6 | MIT OR Apache-2.0 | other platforms | https://github.com/microsoft/windows-rs |
| windows_i686_gnu | 0.52.6 | MIT OR Apache-2.0 | other platforms | https://github.com/microsoft/windows-rs |
| windows_i686_gnullvm | 0.52.6 | MIT OR Apache-2.0 | other platforms | https://github.com/microsoft/windows-rs |
| windows_i686_msvc | 0.52.6 | MIT OR Apache-2.0 | other platforms | https://github.com/microsoft/windows-rs |
| windows_x86_64_gnu | 0.52.6 | MIT OR Apache-2.0 | other platforms | https://github.com/microsoft/windows-rs |
| windows_x86_64_gnullvm | 0.52.6 | MIT OR Apache-2.0 | other platforms | https://github.com/microsoft/windows-rs |
| windows_x86_64_msvc | 0.52.6 | MIT OR Apache-2.0 | runner | https://github.com/microsoft/windows-rs |
| winit | 0.30.13 | Apache-2.0 | runner | https://github.com/rust-windowing/winit |
| winnow | 1.0.4 | MIT | other platforms | https://github.com/winnow-rs/winnow |
| wit-bindgen | 0.57.1 | Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT | other platforms | https://github.com/bytecodealliance/wit-bindgen |
| writeable | 0.6.4 | Unicode-3.0 | runner | https://github.com/unicode-org/icu4x |
| x11-dl | 2.21.0 | MIT | other platforms | https://github.com/AltF02/x11-rs.git |
| x11rb | 0.13.2 | MIT OR Apache-2.0 | other platforms | https://github.com/psychon/x11rb |
| x11rb-protocol | 0.13.2 | MIT OR Apache-2.0 | other platforms | https://github.com/psychon/x11rb |
| xcursor | 0.3.11 | MIT | other platforms | https://github.com/esposm03/xcursor-rs |
| xkbcommon-dl | 0.4.2 | MIT | other platforms | https://github.com/rust-windowing/xkbcommon-dl |
| xkeysym | 0.2.1 | MIT OR Apache-2.0 OR Zlib | other platforms | https://github.com/notgull/xkeysym |
| yeslogic-fontconfig-sys | 6.0.1 | MIT | other platforms | https://github.com/yeslogic/fontconfig-rs |
| yoke | 0.8.4 | Unicode-3.0 | runner | https://github.com/unicode-org/icu4x |
| yoke-derive | 0.8.4 | Unicode-3.0 | build or test | https://github.com/unicode-org/icu4x |
| zerocopy | 0.8.59 | BSD-2-Clause OR Apache-2.0 OR MIT | runner | https://github.com/google/zerocopy |
| zerocopy-derive | 0.8.59 | BSD-2-Clause OR Apache-2.0 OR MIT | build or test | https://github.com/google/zerocopy |
| zerofrom | 0.1.8 | Unicode-3.0 | runner | https://github.com/unicode-org/icu4x |
| zerofrom-derive | 0.1.8 | Unicode-3.0 | build or test | https://github.com/unicode-org/icu4x |
| zerotrie | 0.2.5 | Unicode-3.0 | runner | https://github.com/unicode-org/icu4x |
| zerovec | 0.11.9 | Unicode-3.0 | runner | https://github.com/unicode-org/icu4x |
| zerovec-derive | 0.11.7 | Unicode-3.0 | build or test | https://github.com/unicode-org/icu4x |
| zune-core | 0.5.3 | MIT OR Apache-2.0 OR Zlib | runner | https://github.com/etemesi254/zune-image |
| zune-jpeg | 0.5.15 | MIT OR Apache-2.0 OR Zlib | runner | https://github.com/etemesi254/zune-image/tree/dev/crates/zune-jpeg |
