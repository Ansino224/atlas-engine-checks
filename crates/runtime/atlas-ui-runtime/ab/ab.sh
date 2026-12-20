set -e; mkdir -p ab
build() { cargo bench --locked -p atlas-ui-runtime --bench ui --no-run; rm -f "ab/$1.exe"; cp "$(ls -t target/release/deps/ui-*.exe | head -1)" "ab/$1.exe"; }
build new
git apply crates/runtime/atlas-ui-runtime/ab/base.patch
touch crates/runtime/atlas-ui-runtime/src/lib.rs crates/framework/atlas-ui-host/src/lib.rs
build old
cd crates/runtime/atlas-ui-runtime
for i in 1 2 3 4 5 6; do for v in old new; do echo "== $v $i"; ../../../ab/$v.exe --bench 'hud_300|frame_|list_10000|sync|focus'; done; done
