//! The locals that hold state, found by the text of a script.

use super::held_locals;

/// The names and lines told of `text`.
fn told(text: &str) -> Vec<String> {
    held_locals("scripts/a.lua", text)
        .iter()
        .map(|d| {
            let of = |key| &d.args.iter().find(|(k, _)| *k == key).unwrap().1;
            format!("{}:{}", of("name"), of("line"))
        })
        .collect()
}

#[test]
fn a_local_that_a_function_assigns_holds_state() {
    let text = "local a, b = 1, 2\nlocal c\nlocal d = 4\nlocal e = 5\nlocal f = 6
function tick()
    a = a + 1
    e, c = 2, 3
    return b, d == 4, ({ d = 1 }).d
end
f = 7
";
    assert_eq!(told(text), ["a:1", "c:2", "e:4"]);
}

#[test]
fn a_table_or_a_call_that_a_function_uses_holds_state() {
    let text = "local seen = {}
local made = setmetatable
local called = make(1)
local third = #\"x\", \"x\":rep(2)
local quiet = {}
local both, rest = 1, f{}
local last, more = f\"x\"
local deep = function() local t = {}; return {} end
local after = (deep)
function tick()
    seen[1] = made; called.x = third; both = both
    print(rest, last, more, deep, after)
end
return quiet
";
    let expected = ["seen:1", "called:3", "both:6", "rest:6", "last:7", "more:7"];
    assert_eq!(told(text), expected);
}

#[test]
fn what_is_marked_shadowed_or_of_a_function_is_not_told() {
    let text = "local const <const>, shut <close> = {}, nil
local over = {}
local arg = {}
local i, k, v = 0, {}, {}
local inner = 1
local up = 1
function tick(arg)
    const.x = 1
    local over = over_there
    over = 2; over[1] = 3
    arg = 4
    for i = 1, 3 do i = 2 end
    for k, v in pairs(x) do k, v = v, k end
    local function helper(inner) inner = 2 end
    if x then local up = 1; up = 2 else up = 3 end
    local t = { inner = 1, [2] = function() return 1 end }
    t.over, t.arg = 1, 2
    e.i = 1; e:v()
end
";
    assert_eq!(told(text), ["up:6"]);
}

#[test]
fn the_scope_of_a_name_begins_after_its_values_and_ends_with_its_block() {
    let text = "do local a = 0; function one() a = 1 end end
function two() a = 2 end
local b = function() b = 1; local c = 2; c = 3 end
local n = 1
function three() local n = n; n = 2 end
function four() n = 5 end
local function five() five = nil end
repeat local r = 1; function six() r = 2 end until r
";
    assert_eq!(told(text), ["a:1", "n:4", "five:7", "r:8"]);
}

#[test]
fn texts_numbers_and_comments_are_not_code() {
    let text = "local a = 1 -- a = 2 }}} end
local b = [==[ function x() b = 1 end ]] ]==] --[[ local c = {}
]] local d = 0x1p4 local e = .5e-3
function tick()
    local s = 'a = \\'1' .. \"b = 2\" -- d = 3
    if a <= 1 and b >= 2 or d ~= e or e == 1 then return s // 2 end
end
";
    assert_eq!(told(text), Vec::<String>::new());
}

#[test]
fn any_text_is_read_without_a_panic() {
    let pieces = [
        "local", "function", "end", "do", "for", "in", "until", "a", "b", "=", ",", "(", ")", "[",
        "]", "{", "}", ".", ":", "<", ">", "'x'", "[[y]]", "--", "\n", "1", "\u{e9}", "\"",
        "repeat",
    ];
    let mut random = atlas_math::Pcg32::new(3, 5);
    for _ in 0..4000 {
        let text: Vec<&str> = (0..random.next_u32() % 24)
            .map(|_| pieces[random.next_u32() as usize % pieces.len()])
            .collect();
        let _ = held_locals("a.lua", &text.join(" "));
        let _ = held_locals("a.lua", &text.concat());
    }
}
