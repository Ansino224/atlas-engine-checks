use atlas_script_as::{
    document_symbols, folding_ranges, parse, FoldKind, FoldingRange, LineIndex, Position, Symbol,
    SymbolKind as K,
};

use super::common::SAMPLES;

fn sample(name: &str) -> &'static str {
    SAMPLES
        .iter()
        .find(|(n, _)| *n == name)
        .map(|(_, t)| *t)
        .unwrap()
}

fn outline(symbols: &[Symbol]) -> Vec<(String, K)> {
    symbols.iter().map(|s| (s.name.clone(), s.kind)).collect()
}

fn named<'a>(symbols: &'a [Symbol], name: &str) -> &'a Symbol {
    symbols.iter().find(|s| s.name == name).unwrap()
}

#[test]
fn document_symbols_for_a_sample_file() {
    let text = sample("classes.as");
    let tree = parse("classes.as", text).tree;
    let symbols = document_symbols(&tree);
    assert_eq!(
        outline(&symbols),
        vec![
            ("Shape".to_owned(), K::Interface),
            ("Named".to_owned(), K::Interface),
            ("Remote".to_owned(), K::Interface),
            ("Counted".to_owned(), K::Mixin),
            ("Base".to_owned(), K::Class),
            ("Square".to_owned(), K::Class),
            ("Forward".to_owned(), K::Class),
            ("Elsewhere".to_owned(), K::Class),
        ]
    );
    let base = named(&symbols, "Base");
    assert_eq!(
        outline(&base.children),
        vec![
            ("size".to_owned(), K::Field),
            ("id".to_owned(), K::Field),
            ("link".to_owned(), K::Field),
            ("Base".to_owned(), K::Constructor),
            ("Base".to_owned(), K::Constructor),
            ("~Base".to_owned(), K::Destructor),
            ("area".to_owned(), K::Method),
            ("name".to_owned(), K::Property),
            ("value".to_owned(), K::Property),
            ("hidden".to_owned(), K::Method),
            ("Listener".to_owned(), K::Funcdef),
        ]
    );
    assert_eq!(
        outline(&named(&symbols, "Shape").children),
        vec![
            ("area".to_owned(), K::Method),
            ("name".to_owned(), K::Property)
        ]
    );
    // The selection is the name; the range is the whole declaration.
    let area = named(&base.children, "area");
    assert_eq!(&text[area.selection.clone()], "area");
    assert!(text[area.range.clone()].starts_with("double area() const {"));
    assert!(text[area.range.clone()].trim_end().ends_with('}'));
    for symbol in &symbols {
        assert!(symbol.range.start <= symbol.selection.start);
        assert!(symbol.selection.end <= symbol.range.end);
    }

    let text = sample("declarations.as");
    let symbols = document_symbols(&parse("declarations.as", text).tree);
    let names: Vec<(String, K)> = outline(&symbols);
    assert_eq!(names[0], ("tools::util".to_owned(), K::Namespace));
    assert_eq!(
        outline(&symbols[0].children),
        vec![
            ("counter".to_owned(), K::Variable),
            ("scale".to_owned(), K::Variable),
            ("offset".to_owned(), K::Variable),
            ("next".to_owned(), K::Function),
            ("inner".to_owned(), K::Namespace),
        ]
    );
    for expected in [
        ("Colour", K::Enum),
        ("real", K::Typedef),
        ("Predicate", K::Funcdef),
        ("helper", K::Import),
        ("remoteCall", K::Function),
        ("origin", K::Variable),
        ("main", K::Function),
    ] {
        assert!(
            names.contains(&(expected.0.to_owned(), expected.1)),
            "{expected:?}"
        );
    }
    assert_eq!(
        outline(&named(&symbols, "Colour").children),
        vec![
            ("Red".to_owned(), K::EnumValue),
            ("Green".to_owned(), K::EnumValue),
            ("Blue".to_owned(), K::EnumValue),
        ]
    );
}

#[test]
fn folding_ranges_for_blocks() {
    let text = "\
/* Two
   lines */
class A {
    void f() {
        int x = 1;
    }
    void g() {}
}
int[] list = {
    1, 2
};
";
    let ranges = folding_ranges(&parse("f.as", text).tree);
    let region = |start_line, end_line| FoldingRange {
        start_line,
        end_line,
        kind: FoldKind::Region,
    };
    assert_eq!(
        ranges,
        vec![
            FoldingRange {
                start_line: 0,
                end_line: 1,
                kind: FoldKind::Comment,
            },
            region(2, 7),
            region(3, 5),
            region(8, 10),
        ]
    );
    // A broken file still folds what it can.
    assert_eq!(
        folding_ranges(&parse("b.as", "void f() {\n    x(;\n}\n").tree),
        vec![region(0, 2)]
    );

    // Positions count UTF-16 code units on 0-based lines.
    let index = LineIndex::new("a\nb\u{e9}\u{1f600}c\n"); // lang-ignore
    assert_eq!(
        index.position(0),
        Position {
            line: 0,
            character: 0
        }
    );
    assert_eq!(
        index.position(2),
        Position {
            line: 1,
            character: 0
        }
    );
    let c = "a\nb\u{e9}\u{1f600}".len(); // lang-ignore
    assert_eq!(
        index.position(c),
        Position {
            line: 1,
            character: 4
        }
    );
    assert_eq!(
        index.position(1000),
        Position {
            line: 2,
            character: 0
        }
    );
}
