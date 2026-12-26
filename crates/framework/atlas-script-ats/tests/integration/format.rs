//! The one format.

use atlas_script_ats::{format, format_snippet, parse};

use super::common::{shape, WHOLE};

/// The text formats to `pretty`, which formats to itself.
fn becomes(text: &str, pretty: &str) {
    assert_eq!(format_snippet("f.ats", text).unwrap(), pretty);
    assert_eq!(
        format_snippet("f.ats", pretty).unwrap(),
        pretty,
        "not stable"
    );
}

#[test]
fn the_file_with_every_form_is_in_the_one_format() {
    assert_eq!(format("whole.ats", WHOLE).unwrap(), WHOLE);
}

#[test]
fn spaces_are_the_same_everywhere() {
    becomes(
        "let  a=f ( 1 ,b :2 ) [ 3 ] . c+- 1\nif not( a==1 ):return\nlet m={ \"a\" :1 }\nlet t=\"{ a :.2}\"\n",
        "let a = f(1, b: 2)[3].c + -1\nif not (a == 1): return\nlet m = {\"a\": 1}\nlet t = \"{a:.2}\"\n",
    );
    becomes(
        "@range( 0,1 )@unit( \"m\" )\nfunc f [T:Ordered]( a:List [ int ]or none=none )->int :\n    pass",
        "@range(0, 1) @unit(\"m\")\nfunc f[T: Ordered](a: List[int] or none = none) -> int:\n    pass\n",
    );
}

#[test]
fn empty_lines_are_one_at_most_and_none_at_the_edges() {
    becomes(
        "\n\nfunc f():\n\n\n    a()\n\n\n\n    b()   \n\n\n# end  \n\n",
        "func f():\n    a()\n\n    b()\n\n# end\n",
    );
    becomes("a()\r\n\r\n\r\nb()\r\n", "a()\n\nb()\n");
}

#[test]
fn comments_stand_at_a_level_and_keep_their_column() {
    becomes(
        "if a:\n  # in\n    b()  \t # b\n       # still in\n  # out\nelse:   # e\n    c()          # far\n# end\n",
        "if a:\n    # in\n    b()      # b\n    # still in\n    # out\nelse:   # e\n    c()          # far\n# end\n",
    );
    becomes("let a   =   1 # one\n", "let a = 1     # one\n");
    becomes("let a=1# one\n", "let a = 1  # one\n");
}

#[test]
fn a_group_is_on_one_line_or_one_item_a_line() {
    // Broken by the person and short: joined.
    becomes("f(\n  1,\n  2\n)\n", "f(1, 2)\n");
    // A last comma or a comment keeps it open.
    becomes(
        "f(1, [2, 3,])\n",
        "f(\n    1,\n    [\n        2,\n        3,\n    ],\n)\n",
    );
    becomes(
        "f(  # first\n  1, # one\n  # two\n  2\n  # end\n)\n",
        "f(\n    # first\n    1,  # one\n    # two\n    2,\n    # end\n)\n",
    );
    // Too long for a line of a hundred.
    let word = "abcdefghi".repeat(5);
    becomes(
        &format!("let a = first(1).second({word}, {word}, [1, 2])\n"),
        &format!("let a = first(1).second(\n    {word},\n    {word},\n    [1, 2],\n)\n"),
    );
    becomes(
        &format!("if ({word} == 1 and {word} == 2 or {word} == 3):\n    a()\n"),
        &format!("if (\n    {word} == 1 and {word} == 2\n    or {word} == 3\n):\n    a()\n"),
    );
    // A text is never broken, so a value inside it is not either.
    becomes(
        &format!("log(\"{word} {word} {{f(1, 2)}}\")\n"),
        &format!("log(\n    \"{word} {word} {{f(1, 2)}}\",\n)\n"),
    );
}

#[test]
fn a_file_without_its_first_line_gets_it() {
    assert_eq!(
        format("f.ats", "## A lamp.\ncomponent Lamp:\n    pass\n").unwrap(),
        "#! atlas script 1\n\n## A lamp.\ncomponent Lamp:\n    pass\n"
    );
    assert_eq!(format("f.ats", "").unwrap(), "#! atlas script 1\n");
}

#[test]
fn a_file_with_errors_is_left_alone() {
    let error = format("f.ats", "#! atlas script 1\nfunc f(:\n    pass\n").unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-ATS-0032");
    let _ = shape(&parse("f.ats", WHOLE).tree);
}
