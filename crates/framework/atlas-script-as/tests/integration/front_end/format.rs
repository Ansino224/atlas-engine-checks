use atlas_script_as::{format, lex, parse, TokenKind};

use super::common::{significant, SAMPLES};

/// The sample with its layout taken away: every run of spaces becomes two spaces, every line
/// loses its indentation (line breaks, and so comments and blank lines, stay where they were).
fn flattened(text: &str) -> String {
    let lexed = lex("f.as", text);
    lexed
        .tokens
        .iter()
        .map(|t| {
            let piece = &text[t.start..t.end];
            if t.kind != TokenKind::Whitespace {
                piece.to_owned()
            } else if piece.contains('\n') {
                "\n".repeat(piece.matches('\n').count())
            } else {
                "  ".to_owned()
            }
        })
        .collect()
}

#[test]
fn formatter_round_trip_is_stable_and_idempotent() {
    for (file, text) in SAMPLES {
        // Every sample is written in the formatter's layout.
        let once = format(file, text).unwrap();
        assert_eq!(once, text, "{file} is not in the formatter's layout");
        // The layout comes from the tree, not from the input's spacing.
        let messy = flattened(text);
        let again = format(file, &messy).unwrap();
        assert_eq!(
            again, text,
            "{file}: the flattened sample formats differently"
        );
    }

    let messy = "\
namespace  n{int   f(int a,int b){if(a>b){return a;}else{return b;}}
class C:B{C(){}~C(){}int v{get{return 1;}}}
enum E{A,B=2}
void g(){for(int i=0;i<3;i++)x+=i;switch(x){case 1:y();break;default:z();}
do{x--;}while(x>0);
array<array<int>>q={{1,2},{3}};auto l=function(a){return a;};h(@q,name:1);}
}";
    let once = format("m.as", messy).unwrap();
    assert_eq!(
        once,
        "\
namespace n {
    int f(int a, int b) {
        if (a > b) {
            return a;
        } else {
            return b;
        }
    }
    class C : B {
        C() {}
        ~C() {}
        int v {
            get {
                return 1;
            }
        }
    }
    enum E {
        A,
        B = 2
    }
    void g() {
        for (int i = 0; i < 3; i++) x += i;
        switch (x) {
            case 1:
                y();
                break;
            default:
                z();
        }
        do {
            x--;
        } while (x > 0);
        array<array<int>> q = {{1, 2}, {3}};
        auto l = function(a) {
            return a;
        };
        h(@q, name: 1);
    }
}
"
    );
    // Idempotent, and the same tokens as the input apart from trivia.
    assert_eq!(format("m.as", &once).unwrap(), once);
    assert_eq!(
        significant(&parse("m.as", &once).tree),
        significant(&parse("m.as", messy).tree)
    );
    // Operators that would join without a space keep it.
    let tight = "void f() { a = - -b; c = + +d; e = a - -b; }";
    let pretty = format("t.as", tight).unwrap();
    assert!(
        pretty.contains("a = - -b;") && pretty.contains("c = + +d;"),
        "{pretty}"
    );
    assert_eq!(
        significant(&parse("t.as", &pretty).tree),
        significant(&parse("t.as", tight).tree)
    );
    // Line endings become LF and the file ends with one line feed.
    assert_eq!(
        format("c.as", "int a;\r\nint b;\r\n\r\n\r\n").unwrap(),
        "int a;\nint b;\n"
    );
    assert_eq!(format("e.as", "").unwrap(), "");
}
