//! The list of the variants made at the start of a run (SH-6).

use crate::{WarmUp, WARM_UP_FILE};

const ROCK: &str = "materials/rock.material-type.atl";

fn whole() -> WarmUp {
    let mut list = WarmUp::default();
    list.add(ROCK, "o_moss=true,o_quality=low");
    list.add("materials/old wall.material-type.atl", "-");
    list.add(ROCK, "o_moss=false,o_quality=low");
    list
}

#[test]
fn old_shader_warm_up_fixtures_load() {
    let text = include_str!("../tests/fixtures/formats/shader_warm_up/v1/warm-up.txt");
    let read = WarmUp::read(WARM_UP_FILE, text).unwrap();
    assert_eq!(read, whole());
    assert_eq!((read.len(), read.is_empty()), (3, false));
    let windows = whole().text().replace('\n', "\r\n");
    assert_eq!(WarmUp::read(WARM_UP_FILE, &windows).unwrap(), whole());
}

#[test]
fn a_variant_is_listed_once_in_the_order_it_came() {
    let mut list = whole();
    list.add(ROCK, "o_moss=true,o_quality=low");
    assert_eq!(list, whole());
    let options: Vec<&str> = list.iter().map(|(_, options)| options).collect();
    assert_eq!(
        options,
        [
            "o_moss=true,o_quality=low",
            "-",
            "o_moss=false,o_quality=low"
        ]
    );
}

#[test]
fn a_damaged_list_says_the_line() {
    let head = "//! atlas shader_warm_up 1\n";
    for (text, line) in [
        (String::new(), "line 1"),
        ("//! atlas shader_warm_up 2\n".to_owned(), "line 1"),
        (format!("{head}\nrock\n"), "line 3"),
    ] {
        let error = WarmUp::read(WARM_UP_FILE, &text).unwrap_err();
        assert_eq!(error.code().to_string(), "ATL-MATERIAL-0001", "{text}");
        assert!(error.to_string().contains(line), "{error}");
    }
}
