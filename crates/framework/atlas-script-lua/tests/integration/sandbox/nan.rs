//! No script sees the sign or the payload of a `NaN` (L-script-lua-27): the processor gives them,
//! and `0 / 0` has a set sign on x86-64 and a clear one on aarch64, which each C library writes
//! in its own way (`-nan(ind)`, `-nan`, `nan`).

use crate::common::{get, load, load_code, mover, run, run_text};
use atlas_ecs::World;

/// Ways a script gets a `NaN`, with a sign and a payload of each kind.
const MADE: [&str; 8] = [
    "0 / 0",
    "-(0 / 0)",
    "math.huge - math.huge",
    "-(math.huge * 0)",
    "math.fmod(math.huge, 1.0)",
    "math.huge % 2",
    "string.unpack('<d', '\\x07\\0\\0\\0\\0\\0\\xf8\\xff')",
    "string.unpack('<d', '\\x07\\0\\0\\0\\0\\0\\xf8\\x7f')",
];

/// Fails for each `NaN` of [`MADE`] and each row whose expression on `n` is not the text beside it.
fn gives(rows: &[(&str, &str)]) {
    let mut wrong = Vec::new();
    for made in MADE {
        for (expression, wanted) in rows {
            let mut system = load(&format!(
                "access = {{ reads = {{ \"Mover\" }} }}
                function tick(e)
                    local n = {made}
                    local got = {expression}
                    if got ~= {wanted} then error(\"gave <\" .. got .. \">\") end
                end"
            ));
            let mut world = World::new();
            world.spawn((mover(0.0, 0.0, 0),)).unwrap();
            for failure in run_text(&mut system, &mut world) {
                wrong.push(format!("n = {made}, {expression}: {failure}"));
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn a_script_never_sees_the_sign_of_a_nan() {
    gives(&[
        ("tostring(n)", "'nan'"),
        ("tostring(-n)", "'nan'"),
        ("n .. ''", "'nan'"),
        ("'a' .. n .. -n", "'anannan'"),
        ("table.concat({ n, -n }, ' ')", "'nan nan'"),
        ("string.upper(n)", "'NAN'"),
        ("string.rep(n, 2)", "'nannan'"),
        ("('x'):gsub('x', function() return n end)", "'nan'"),
        ("('x'):gsub('x', { x = n })", "'nan'"),
        ("math.type(n)", "'float'"),
    ]);
}

#[test]
fn a_nan_in_a_format_is_the_same_on_every_machine() {
    gives(&[
        ("string.format('%s', n)", "'nan'"),
        ("string.format('%f', n)", "'nan'"),
        ("string.format('%g', -n)", "'nan'"),
        ("string.format('%e', n)", "'nan'"),
        ("string.format('%a', n)", "'nan'"),
        ("string.format('%A', n)", "'NAN'"),
        ("string.format('%G', n)", "'NAN'"),
        ("('%.2f'):format(n)", "'nan'"),
        ("string.format('%6.1f|%-6g|', n, -n)", "'   nan|nan   |'"),
        ("string.format('%06.1f', n)", "'   nan'"),
        ("string.format('%+f', n)", "'+nan'"),
        ("string.format('%d %f %s', 1, n, n)", "'1 nan nan'"),
        ("string.format('%q', n)", "'(0/0)'"),
    ]);
}

#[test]
fn a_packed_nan_is_the_same_on_every_machine() {
    gives(&[
        ("string.pack('<d', n)", "'\\0\\0\\0\\0\\0\\0\\xf8\\x7f'"),
        ("string.pack('<n', -n)", "'\\0\\0\\0\\0\\0\\0\\xf8\\x7f'"),
        ("string.pack('>f', n)", "'\\x7f\\xc0\\0\\0'"),
        (
            "string.pack('<bdzf', 1, n, 'a', -n)",
            "'\\1\\0\\0\\0\\0\\0\\0\\xf8\\x7fa\\0\\0\\0\\xc0\\x7f'",
        ),
    ]);
}

#[test]
fn a_nan_in_a_component_has_one_pattern() {
    for made in MADE {
        for sign in ["", "-"] {
            let mut system = load(&format!(
                "access = {{ writes = {{ \"Mover\" }} }}
                function tick(e)
                    local n = {made}
                    e.Mover.offset.z = {sign}n
                    e.Mover.count = 1
                end"
            ));
            let mut world = World::new();
            let entity = world.spawn((mover(0.0, 0.0, 0),)).unwrap();
            assert!(run(&mut system, &mut world).is_empty(), "{made}");
            let m = get(&world, entity);
            assert_eq!(m.count, 1, "{made}");
            let found = m.offset.z.to_bits();
            assert_eq!(found, 0x7ff8_0000_0000_0000, "{sign}{made}: {found:x}");
        }
    }
}

/// As in stock Lua, by every road to a write; a read finds nothing.
#[test]
fn a_nan_is_no_key_of_a_table() {
    for body in [
        "local t = {} t[n] = 1",
        "local t = {} t[n] = nil",
        "local t = { [n] = 1 }",
        "rawset({}, n, 1)",
    ] {
        let text = format!("access = {{}}\nlocal n = -(0 / 0)\n{body}\nfunction tick(e) end\n");
        assert_ne!(load_code(&text), "loaded", "{body}");
    }
    let read = "access = {}\nlocal t, n = { 1 }, 0 / 0
        if t[n] ~= nil or rawget(t, n) ~= nil then error('found') end\nfunction tick(e) end\n";
    assert_eq!(load_code(read), "loaded");
}

/// A `NaN` is equal to nothing, itself included, and no whole number comes of it.
#[test]
fn a_nan_compares_and_converts_as_in_stock_lua() {
    gives(&[
        (
            "tostring(n == n or n < n or n >= n or n < 1 or n > 1)",
            "'false'",
        ),
        ("tostring(n ~= n)", "'true'"),
        ("tostring(rawequal(n, n))", "'false'"),
        ("tostring(math.tointeger(n))", "'nil'"),
        ("tostring(tonumber('nan'))", "'nil'"),
    ]);
}
