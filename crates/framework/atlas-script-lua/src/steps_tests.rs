//! The count written into a text: what it puts where, and that the text does what it did.

use mlua::{Function, Lua, Table, Value};
use proptest::prelude::*;

use super::{counted, Count, Refused};

fn script(text: &str) -> String {
    let out = counted(text.as_bytes(), Count::Script).unwrap_or_else(|e| panic!("{text}: {e:?}"));
    String::from_utf8(out).unwrap()
}

/// The counted text with short words for what is put in: `<3>` for a start or a `goto` back,
/// `[3]` for a turn, `{` and `}` around an outermost loop, `^` where a loop is left early.
fn short(text: &str) -> String {
    let mut out = script(text);
    let swap = |out: &mut String, from: &str, to: &str| *out = out.replace(from, to);
    swap(&mut out, "local __atlas_c=... return function(...)", "");
    swap(&mut out, " do local l=__atlas_c[1]-(", "<");
    swap(
        &mut out,
        ") __atlas_c[1]=l if l<0 then __atlas_c.m(0) end end ",
        ">",
    );
    swap(&mut out, " __atlas_n=__atlas_n+", "[");
    swap(
        &mut out,
        " if __atlas_n>1000 then __atlas_n=__atlas_c.m(__atlas_n) end ",
        "]",
    );
    swap(&mut out, " do local __atlas_n=0 ", "{");
    swap(&mut out, " __atlas_c[1]=__atlas_c[1]-__atlas_n end ", "}");
    swap(&mut out, " __atlas_c[1]=__atlas_c[1]-__atlas_n ", "^");
    swap(&mut out, " local __atlas_k=__atlas_c.k('#',...)", "$");
    swap(&mut out, "__atlas_", "");
    out.strip_suffix("\nend").unwrap().to_owned()
}

#[test]
fn the_count_goes_at_functions_loops_and_gotos_back() {
    for (text, want) in [
        ("", "<1>"),
        ("f{}", "<1>f{}"),
        ("f{} g{}", "<3>f{} g{}"),
        // A loop pays for its own body, what is around it does not.
        ("while f() do f{} end", "<1>{while f() do[3] f{} end}"),
        (
            "while a do while b do f{} g{} end end",
            "<1>{while a do[2] while b do[4] f{} g{} end end}",
        ),
        (
            "repeat local a = f() until a",
            "<1>{repeat[4] local a = f() until a}",
        ),
        ("for i = 1, 2 do f() end", "<4>{for i = 1, 2 do[1] f() end}"),
        (
            "for k, v in next, t do f() end",
            "<5>{for k, v in next, t do[1] f() end}",
        ),
        (
            "local function f() f{} end",
            "<1>local function f()<3> f{} end",
        ),
        (
            "local function f(a) return a end",
            "<1>local function f(a)<3> return a end",
        ),
        ("g { f = function() end }", "<3>g { f = function()<1> end }"),
        // Left early, a loop gives back what it counted.
        (
            "for i = 1, 2 do if i then return i end end",
            "<4>{for i = 1, 2 do[3] if i then ^return i end end}",
        ),
        ("return 1", "<1>return 1"),
        ("while a do break end", "<1>{while a do[1] break end}"),
        // A `goto` back is a turn; one forward is not, and leaves the loop or not.
        ("::a:: f{} goto a", "<4>::a:: f{} <2>goto a"),
        (
            "while a do ::b:: f() goto b end",
            "<1>{while a do[5] ::b:: f() [2]goto b end}",
        ),
        (
            "::b:: while a do f() goto b end",
            "<2>::b:: {while a do[3] f() ^<4>goto b end}",
        ),
        (
            "while a do if b then goto c end ::c:: end",
            "<1>{while a do[5] if b then goto c end ::c:: end}",
        ),
        (
            "while a do goto c end ::c::",
            "<2>{while a do[2] ^goto c end} ::c::",
        ),
        // A label of the same name in a block that ended is another one.
        (
            "do ::a:: end while x do goto a end ::a::",
            "<5>do ::a:: end {while x do[2] ^goto a end} ::a::",
        ),
        (
            "while a do do ::b:: end goto b ::b:: end",
            "<1>{while a do[6] do ::b:: end goto b ::b:: end}",
        ),
        // Each `...` costs its values.
        ("f(...)", "$<2+1*k>f(...)"),
        (
            "local function f(...) while a do g(...) h(...) end end",
            "<1>local function f(...)$<3> {while a do[5+2*k] g(...) h(...) end} end",
        ),
        (
            "local function f(...) end",
            "<1>local function f(...)<2> end",
        ),
        (
            "for i = 1, select('#', ...) do f() end",
            "$<6+1*k>{for i = 1, (select('#', ...))*1  do[1] f() end}",
        ),
        // What a `return` hands on beside other values, or past a variable to close.
        ("return f()", "<2>return f()"),
        ("return 1, f()", "<3>return 1, c.v(f())"),
        ("return f(), 1", "<3>return f(), 1"),
        ("return 1, (f())", "<4>return 1, (f())"),
        ("return 1, t.x", "<3>return 1, t.x"),
        ("return 1, t:f 'a'", "<3>return 1, c.v(t:f 'a')"),
        ("return 1, ...", "$<2+1*k>return 1, ..."),
        (
            "local a <close> = b return f()",
            "<5>local a <close> = b return c.v(f())",
        ),
        (
            "local a <const> = 1 return f()",
            "<5>local a <const> = 1 return f()",
        ),
    ] {
        assert_eq!(short(text), want, "{text}");
    }
}

#[test]
fn a_long_name_or_text_costs_by_its_length() {
    let text = |n: usize| format!("while a do f'{}' end", "x".repeat(n));
    // The quotes count: 256 bytes are one token, 257 are 33.
    assert!(short(&text(254)).contains("do[2]"), "{}", short(&text(254)));
    assert!(
        short(&text(255)).contains("do[18]"),
        "{}",
        short(&text(255))
    );
}

#[test]
fn only_what_may_be_two_long_texts_is_compared_by_us() {
    let compared = |text: &str| short(text).matches("(c.").count();
    for free in [
        "return x == 1",
        "return x < 'long'",
        "return nil ~= x",
        "return x == true",
        "return x == {}",
        "return x == function() end",
        "return x > -1",
        "return x >= not y",
        "return x == (y < 2)",
        "return x <= (1 + 2 * 3)",
        "local n return n == x",
        "local n = 1 return n < x",
        "local n, m = 1, 2 return x < m",
        "local n = 1 local m = n + 1 return m // 2 <= x",
        "local n = 1 function f() return x < n end",
        "for i = 1, 3 do f(i < x) end",
        "for i = 1, 3 do f(x < i * 2 - 1) end",
        "local n = 1 while n < x do n = n + 1 end",
        "local n = 1 n, m = n + 1, x return n == x",
        "local a, b = 1, 2 a, b = b, a return a < x",
        "local n = 1 do local n = x end return n < x",
        "local n = 1 local f = n and 2 return f < x",
    ] {
        assert_eq!(compared(free), 0, "{free}: {}", short(free));
    }
    for paid in [
        "return x == y",
        "return x ~= y",
        "return x < y",
        "return x <= y",
        "return x > y",
        "return x >= y",
        "return x .. 1 == y",
        "return #x == y",
        "return -x == y",
        "return x + 1 == y",
        "return 1 + x == y",
        "return (x and 1) == y",
        "return x.a == y",
        "return x() == y",
        "return ... == y",
        "local n = x return n < y",
        "local n = 'text' return n < y",
        "local n = 1 n = x return n < y",
        "local n = 1 function f() n = x end return n < y",
        "local n = 1 function n() end return n < y",
        "local n = 1 local function f() n = f end return n < y",
        "local n = 1 n, m = f() return n < y",
        "local a, b = f() return b < y",
        "local a, b, c = 1, 2, 3 a = b b = c c = y return a < x",
        "for i = 1, 3 do i = x f(i < y) end",
        "for i in f do g(i < y) end",
        "function f(n) return n < y end",
        "function t:f() return self < y end",
        "local n = 1 do local n = x return n < y end",
        "local n = 1 do local n = 2 end n = x return n < y",
        "local n = 1 while n < y do n = x end",
    ] {
        assert_eq!(compared(paid), 1, "{paid}: {}", short(paid));
    }
    for (text, want) in [
        ("return x<y", "return (c.lt(x,y))"),
        ("return x == y == z", "return (c.eq(x , y)) == z"),
        ("return (x == y) == z.w", "return ((c.eq(x , y))) == z.w"),
        ("return x == (y == z)", "return x == ((c.eq(y , z)))"),
        ("return a .. b < c + d", "return (c.lt(a .. b , c + d))"),
        ("return a | b >= c & d", "return (c.ge(a | b , c & d))"),
        ("return a and b > c or d", "return a and (c.gt(b , c)) or d"),
        ("return not a ~= b", "return not a ~= b"),
        ("return a <= -b --c", "return (c.le(a , -b)) --c"),
        ("return a << b ~= c ~ d", "return (c.ne(a << b , c ~ d))"),
        ("for i = 1, n do end", "{for i = 1, (n)*1  do[1] end}"),
        (
            "for i = -1, #t, s + 1 do end",
            "{for i = -1, (#t)*1 , (s + 1)*1  do[1] end}",
        ),
        (
            "local n = 2 for i = n, 2 * n do end",
            "{for i = n, 2 * n do[1] end}",
        ),
    ] {
        let short = short(text);
        assert!(short.contains(want), "{text}: {short}");
    }
}

#[test]
fn a_write_goes_through_the_sandbox() {
    for (text, want) in [
        ("local a a = 1", "local a a = 1"),
        (
            "x = 1",
            " do local v= 1 if v==nil or c.w[_ENV] then \
             c.f(\" (upvalue '_ENV')\",_ENV,\"x\",v) else _ENV.x=v end end ",
        ),
        (
            "local a a.x = f()",
            " do local v= f() if v==nil or c.w[a] then \
             c.f(\" (local 'a')\",a,\"x\",v) else a.x=v end end ",
        ),
        (
            "local a a[1] = 2, 3",
            " do local v= 2, 3 if v==nil or c.w[a] then \
             c.f(\" (local 'a')\",a,1,v) else a[1]=v end end ",
        ),
        (
            "local a, n = b, 1 a[n] = 2",
            " do local v= 2 if v==nil or c.w[a] then \
             c.f(\" (local 'a')\",a,n,v) else a[n]=v end end ",
        ),
        // What is read twice may change between, or is no number.
        (
            "local a, n = b, k a[n] = 2",
            " c.s(\" (local 'a')\",a,n , 2)",
        ),
        ("local a a[k] = 2", " c.s(\" (local 'a')\",a,k , 2)"),
        ("local a a['x'] = 2", " c.s(\" (local 'a')\",a,'x' , 2)"),
        ("local a a[-1] = 2", " c.f(\" (local 'a')\",a,-1 , 2)"),
        (
            "local a a.__mode = 2",
            " c.s(\" (local 'a')\",a,\"__mode\" , 2)",
        ),
        ("a.x = 1", " c.f(\" (global 'a')\",a,\"x\" , 1)"),
        ("a.b.c = 1, 2", " c.f(\" (field 'b')\",a.b,\"c\" , 1, 2)"),
        ("a.__index = b", " c.s(\" (global 'a')\",a,\"__index\" , b)"),
        ("a[1].x = 1", " c.f(\" (field '?')\",a[1],\"x\" , 1)"),
        ("f().x = 1", " c.f(\"\",f(),\"x\" , 1)"),
        ("a[1] = 2", " c.f(\" (global 'a')\",a,1 , 2)"),
        ("a['x'] = 2", " c.s(\" (global 'a')\",a,'x' , 2)"),
        ("a[k] = b[k]", " c.s(\" (global 'a')\",a,k , b[c.i(k)])"),
        (
            "local n = 1 a[n + 1] = b[n]",
            " c.f(\" (global 'a')\",a,n + 1 , b[n])",
        ),
        ("g { [k] = 1, [1] = 2 }", "g { [c.i(k)] = 1, [1] = 2 }"),
        ("local x = a[b[k]]", "local x = a[c.i(b[c.i(k)])]"),
        (
            "local a a, b[k].c, d = f()",
            " do local t0,t1,k1,t2=0, b[c.i(k)],\"c\", 0  local v0,v1,v2= f()\
             \x20c.s(\" (upvalue '_ENV')\",_ENV,\"d\",v2) c.s(\" (field '?')\",t1,k1,v1) a=v0 end ",
        ),
        ("local a, b a, b = b, a", "local a, b a, b = b, a"),
        ("local _ENV _ENV = 1", "local _ENV _ENV = 1"),
        ("_ENV = 1", "_ENV = 1"),
        (
            "function x() end",
            " c.f(\" (upvalue '_ENV')\",  _ENV,\"x\",function()<1> end)",
        ),
        (
            "function a.b.c(x) end",
            " c.f(\" (field 'b')\", a.b,\"c\",function(x)<2> end)",
        ),
        (
            "function a:b() end",
            " c.f(\" (global 'a')\", a,\"b\",function(self)<1> end)",
        ),
        (
            "function a:__call(...) end",
            " c.s(\" (global 'a')\", a,\"__call\",function(self,...)<2> end)",
        ),
        ("local x function x() end", "local x function x()<1> end"),
    ] {
        let short = short(text);
        let spaced = |text: &str| text.split_whitespace().collect::<Vec<_>>().join(" ");
        assert!(spaced(&short).contains(&spaced(want)), "{text}: {short}");
    }
}

#[test]
fn a_text_is_read_as_lua_reads_it() {
    // Each hides a loop from a reader that takes the text before it for longer than it is.
    for text in [
        "-- a comment\rwhile true do end",
        "local s = 'a\\z \n  b' while true do end",
        "local s = 'a\\\r\nb' while true do end",
        "local s = 'a\\\n\rb' while true do end",
        "local x = 0xe+1 while true do end",
        "local x = 1e+1 while true do end",
        "local x = 0x1p-1 while true do end",
        "while\x0btrue do end",
        "local s = [==[ ]] ]=] ]==] while true do end",
        "--[[ ]] while true do end",
    ] {
        assert_eq!(
            short(text).matches('[').count() - text.matches('[').count(),
            1,
            "{text}"
        );
        assert!(Lua::new().load(text).into_function().is_ok(), "{text}");
        assert!(
            Lua::new().load(script(text)).into_function().is_ok(),
            "{text}"
        );
    }
}

#[test]
fn a_text_that_cannot_be_counted_is_refused() {
    let refused = |text: &str| counted(text.as_bytes(), Count::Script).unwrap_err();
    assert_eq!(
        refused("x = 1\nlocal __atlas_c = 2"),
        Refused::Name("__atlas_c".to_owned(), 2)
    );
    assert_eq!(refused("x = 1\ny = "), Refused::Unread(2));
    assert_eq!(refused("x = 1\nend y = 1"), Refused::Unread(2));
    assert_eq!(refused("x = @"), Refused::Unread(1));
}

#[test]
fn a_text_as_deep_as_lua_takes_is_counted() {
    for (open, close) in [
        ("f(function() return ", " end)"),
        ("do ", " end "),
        ("x = { ", " } "),
        ("while a do ", " end "),
        ("x = (", ")"),
    ] {
        let lua = Lua::new();
        let deep = |n: usize| {
            let inside = if open.contains("= {") || open.ends_with('(') || open.contains("return") {
                "1"
            } else {
                ""
            };
            let open = if open.starts_with("x = ") {
                format!("x = {}", open.trim_start_matches("x = ").repeat(n))
            } else if open.starts_with("f(") {
                format!("x = {}", open.repeat(n))
            } else {
                open.repeat(n)
            };
            format!("{open}{inside}{}", close.repeat(n))
        };
        let most = (1..200)
            .rev()
            .find(|n| lua.load(deep(*n)).into_function().is_ok());
        let most = most.unwrap();
        assert!(most > 30, "{open}: {most}");
        script(&deep(most));
    }
}

/// What a program logged before it ended, and whether it ended in an error.
fn ran(lua: &Lua, run: &Function) -> (String, bool) {
    let log: Table = lua.create_table().unwrap();
    lua.globals().set("log", log.clone()).unwrap();
    lua.globals().set("g", Value::Nil).unwrap();
    let failed = run.call::<Value>((1, "two", 3.5)).is_err();
    let lines: Vec<String> = log.sequence_values().map(Result::unwrap).collect();
    (lines.join("\n"), failed)
}

/// Runs `text` as it is and counted; both must do the same. Whether it ended well.
fn does_the_same(text: &str) -> bool {
    let lua = Lua::new();
    let helpers = "
        function say(...)
            for i = 1, select('#', ...) do log[#log + 1] = tostring((select(i, ...))):sub(1, 8) end
            return ...
        end
        function two(a, b) return b, a end
        steps = { 1 << 60, k = select, n = 0 }
        -- Every other write is told to take the long way.
        local long = false
        steps.w = setmetatable({}, { __index = function() long = not long return long end })
        function steps.m(n) steps[1] = steps[1] - n steps.n = steps.n + 1 return 0 end
        function steps.v(...) return ... end
        function steps.eq(a, b) return a == b end
        function steps.ne(a, b) return a ~= b end
        function steps.lt(a, b) return a < b end
        function steps.le(a, b) return a <= b end
        function steps.gt(a, b) return a > b end
        function steps.ge(a, b) return a >= b end
        function steps.i(k) return k end
        function steps.f(_, t, k, v) t[k] = v end
        steps.s = steps.f";
    lua.load(helpers).exec().unwrap();
    let plain = lua.load(text).into_function();
    let plain = plain.unwrap_or_else(|e| panic!("{text}\n{e}"));
    let made: Function = lua
        .load(script(text))
        .call(lua.globals().get::<Table>("steps").unwrap())
        .unwrap_or_else(|e| panic!("{text}\n{}\n{e}", script(text)));
    let wanted = ran(&lua, &plain);
    assert_eq!(ran(&lua, &made), wanted, "{text}\n{}", script(text));
    !wanted.1
}

/// An expression over `a`, `b`, `c`, the global `g` and the values of `...`.
fn expression() -> impl Strategy<Value = String> {
    let leaf = prop::sample::select(vec![
        "a", "b", "c", "g", "1", "2.5", "'3'", "'x'", "nil", "true", "...", "(...)", "{}", "#'ab'",
    ]);
    leaf.prop_map(str::to_owned).prop_recursive(3, 12, 3, |of| {
        let operators = vec![
            "+", "-", "*", "/", "//", "%", "..", "==", "~=", "<", "<=", ">", ">=", "and", "or",
            "|", "&", "~", "<<", ">>",
        ];
        prop_oneof![
            4 => (of.clone(), prop::sample::select(operators), of.clone())
                .prop_map(|(a, op, b)| format!("{a} {op} {b}")),
            1 => of.clone().prop_map(|a| format!("({a})")),
            1 => of.clone().prop_map(|a| format!("not {a}")),
            1 => of.clone().prop_map(|a| format!("- {a}")),
            1 => (of.clone(), of.clone()).prop_map(|(a, b)| format!("two({a}, {b})")),
            1 => (of.clone(), of.clone()).prop_map(|(a, b)| format!("({{ {a}, n = {b} }}).n")),
            1 => of.prop_map(|a| format!("(function(...) return 0, say({a}) end)(1, 2)")),
        ]
    })
}

/// Statements that end; `n` counts the turns of what could go on.
fn statements() -> impl Strategy<Value = String> {
    let value = || expression();
    let name = || prop::sample::select(vec!["a", "b", "c", "g"]);
    let simple = prop_oneof![
        (name(), value()).prop_map(|(n, v)| format!("{n} = {v}")),
        (name(), value()).prop_map(|(n, v)| format!("local {n} = {v}")),
        (name(), value(), value()).prop_map(|(n, v, w)| format!("{n}, c = {v}, {w}")),
        (name(), value(), value()).prop_map(|(n, v, w)| format!("t.x, {n}, t[1] = {v}, {w}")),
        (value(), value()).prop_map(|(k, v)| format!("t[{k}] = {v} say(t[{k}], t.x)")),
        value().prop_map(|v| format!("t.x = {v} t[n] = t.x t[2] = {v} say(t.x, t[n], t[2])")),
        (value(), value()).prop_map(|(k, v)| format!("t.of = {{ [{k}] = {v} }} t.of.x = {v}")),
        value().prop_map(|v| format!("function t.of:f(a, ...) return a, {v} end say(t.of:f(b))")),
        value().prop_map(|v| format!("say({v})")),
        value().prop_map(|v| format!("if {v} then goto on end")),
        value().prop_map(|v| format!("if {v} then return a, two(b, {v}) end")),
    ];
    let block = |of: BoxedStrategy<String>| {
        prop::collection::vec(of, 0..4).prop_map(|lines| lines.join("\n"))
    };
    let body = simple.boxed().prop_recursive(3, 24, 4, move |of| {
        let body = || block(of.clone());
        prop_oneof![
            (value(), body(), body()).prop_map(|(v, a, b)| {
                format!("if {v} then do {a} end ::on:: else do {b} end ::on:: end")
            }),
            (value(), body()).prop_map(|(v, a)| {
                format!("while n < 40 and ({v}) do n = n + 1 do {a} end ::on:: end")
            }),
            (value(), body()).prop_map(|(v, a)| {
                format!("repeat n = n + 1 do {a} end ::on:: until n > 40 or ({v})")
            }),
            (value(), body())
                .prop_map(|(v, a)| format!("for i = 1, 3 do say(i < ({v})) do {a} end ::on:: end")),
            body().prop_map(|a| format!("for i, w in ipairs({{ 1, 2 }}) do a = w do {a} end ::on:: end")),
            (body(), any::<u32>()).prop_map(|(a, top)| {
                format!("do ::t{top}:: n = n + 1 do {a} end if n < 40 and n % 3 ~= 0 then goto t{top} end ::on:: end")
            }),
            body().prop_map(|a| format!("say((function(a, ...) do {a} end ::on:: end)(b, a))")),
        ]
        .boxed()
    });
    prop::collection::vec(body, 1..5).prop_map(|lines| {
        format!(
            "local a, b = ... local c, n, t = 1, 0, {{ of = {{}} }}\n{}\n::on::",
            lines.join("\n")
        )
    })
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    #[test]
    fn the_counted_text_does_what_the_text_did(text in statements()) {
        does_the_same(&text);
    }

    #[test]
    fn a_random_expression_gives_what_it_gave(value in expression()) {
        does_the_same(&format!("local a, b = ... local c = 2 say({value})"));
    }
}

#[test]
fn whole_programs_do_the_same() {
    for text in [
        "local t = {} for i = 1, 10 do t[i] = i * 7 % 5 end
        for i = 2, #t do local v, j = t[i], i - 1
            while j > 0 and t[j] > v do t[j + 1] = t[j] j = j - 1 end t[j + 1] = v end
        say(table.unpack(t))",
        "local function fib(n) if n < 2 then return n end return fib(n - 1) + fib(n - 2) end say(fib(12))",
        "local i = 0 ::a:: i = i + 1 for j = 1, 3 do if j == i then goto a end if j > i then goto b end end ::b:: say(i)",
        "local t, i = {}, 1 i, t[i], t[i + 1] = 2, i, 'b', 'c' say(i, t[1], t[2]) t[1], t[1] = 1, 2 say(t[1])
        u = t local x = f f = function() u = { of = u } return 1 end u.y = f() say(u.of.y)
        function name(...) return ... end name, x = 5, name(1, 2) say(name, x)",
        "for i = 1, 3 do for j = 1, 3 do if j == 2 then goto next end say(i, j) ::next:: end end",
        "local t = setmetatable({}, { __lt = function(a, b) return true end, __eq = function() return true end })
        say(t < 1, 1 <  t, t == {}, t == setmetatable({}, getmetatable(t)))",
        "local a <const>, b <close> = 1, nil say(a) return a, two(1, 2)",
        "function g(...) local a, b = ... return select('#', ...), ..., b end say(g(1, nil, nil))",
        "local s = [[\nx]] say(s, 'a\\z  b', \"c\\\n d\") -- end\n;;; say(0x1p4, 3 // 2, 1 ~= 2, ~0)",
    ] {
        assert!(does_the_same(text), "{text}");
    }
}
