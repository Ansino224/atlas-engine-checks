//! The text splice behind undo: exact restore, restore next to other edits, multibyte text and
//! the cases where the place cannot be found again.

use crate::splice::Splice;

/// 200 distinct, ASCII, line-like bytes (every 10 bytes differ), so no context repeats.
fn body(tag: &str) -> String {
    let mut out = String::new();
    for i in 0..20_u32 {
        let line = format!("{tag}{i:08}\n");
        out.push_str(&line);
    }
    out
}

#[test]
fn a_change_is_taken_back_exactly() {
    let old = format!("head\n{}tail\n", body("a"));
    let new = old.replace("a00000007", "a00000007 CHANGED");
    let splice = Splice::between(&old, &new);
    assert_eq!(splice.undo(&new).as_deref(), Some(old.as_str()));
    // An insertion and a deletion.
    let shorter = old.replace("a00000010\n", "");
    assert_eq!(
        Splice::between(&old, &shorter).undo(&shorter).as_deref(),
        Some(old.as_str())
    );
    assert_eq!(
        Splice::between(&shorter, &old).undo(&old).as_deref(),
        Some(shorter.as_str())
    );
}

#[test]
fn a_change_that_did_nothing_is_taken_back_whatever_the_text_became() {
    let text = body("a");
    let splice = Splice::between(&text, &text);
    assert_eq!(
        splice.undo("something else entirely").as_deref(),
        Some("something else entirely")
    );
}

#[test]
fn other_edits_elsewhere_do_not_stop_an_undo() {
    let old = body("a");
    let new = old.replace("a00000007", "a00000007 CHANGED");
    let splice = Splice::between(&old, &new);
    // Edits far from the change, before and after it.
    let current = new
        .replace("a00000000", "a00000000 EARLY")
        .replace("a00000019", "a00000019 LATE");
    let expected = old
        .replace("a00000000", "a00000000 EARLY")
        .replace("a00000019", "a00000019 LATE");
    assert_eq!(splice.undo(&current).as_deref(), Some(expected.as_str()));
}

#[test]
fn a_restored_deletion_goes_back_where_it_was_next_to_other_edits() {
    let old = body("a");
    let new = old.replace("a00000010\n", "");
    let splice = Splice::between(&old, &new);
    // Something was inserted right where the deletion was: the text before it finds the place.
    let current = new.replace("a00000009\n", "a00000009\nINSERTED\n");
    let expected = old.replace("a00000009\n", "a00000009\nINSERTED\n");
    assert_eq!(splice.undo(&current).as_deref(), Some(expected.as_str()));
    // The text before was edited but the text after is intact: it goes before the text after.
    let current = new.replace("a00000009", "a0000000X");
    let expected = old.replace("a00000009", "a0000000X");
    assert_eq!(splice.undo(&current).as_deref(), Some(expected.as_str()));
}

#[test]
fn the_context_after_is_a_few_bytes_not_the_whole_tail() {
    // A deletion near the start (too little text before it to be a place by itself); the text
    // right after it is intact, but far in the tail something else was edited.
    let old = format!("AB{}", body("a"));
    let new = old.replacen("a00000000\n", "", 1);
    let splice = Splice::between(&old, &new);
    let current = new.replace("a00000019", "a0000001X");
    let expected = old.replace("a00000019", "a0000001X");
    assert_eq!(splice.undo(&current).as_deref(), Some(expected.as_str()));
}

#[test]
fn a_place_that_cannot_be_found_again_is_refused() {
    let old = body("a");
    let new = old.replace("a00000007", "a00000007 CHANGED");
    let splice = Splice::between(&old, &new);
    // The changed text itself was edited afterwards.
    assert_eq!(splice.undo(&new.replace("CHANGED", "REWRITTEN")), None);
    // Both sides and the text were edited.
    assert_eq!(splice.undo("nothing alike"), None);
    // A deletion whose surroundings are both gone.
    let new = old.replace("a00000010\n", "");
    let splice = Splice::between(&old, &new);
    assert_eq!(splice.undo(&body("b")), None);
    // Short surroundings are not enough to place a deletion by themselves.
    let old = "one two three four";
    let splice = Splice::between(old, "one two four");
    assert_eq!(splice.undo("one two four"), Some(old.to_owned()));
    assert_eq!(splice.undo("one TWO four"), None);
    assert_eq!(splice.undo("ONE two FOUR"), None);
}

#[test]
fn a_place_that_occurs_twice_is_refused() {
    let splice = Splice::between("k=1;k=1;", "k=1;k=2;");
    assert_eq!(splice.undo("k=1;k=2;").as_deref(), Some("k=1;k=1;"));
    // The text before changed, and "2;" now appears twice: which one is it?
    assert_eq!(splice.undo("k=2;k=2;"), None);
}

#[test]
fn multibyte_text_is_cut_on_character_boundaries() {
    // The change starts and ends inside characters that share a byte.
    for (old, new) in [
        ("x\u{e9}y", "x\u{e8}y"),
        ("x\u{e9}y", "x\u{129}y"),
        ("\u{20ac}\u{20ac}", "\u{20ac}\u{20ad}"),
        ("", "\u{e9}"),
        ("\u{e9}", ""),
    ] {
        let splice = Splice::between(old, new);
        assert_eq!(splice.undo(new).as_deref(), Some(old), "{old:?} to {new:?}");
    }
    // Context windows that would start and end inside a three-byte character.
    let lead = "\u{20ac}".repeat(40);
    let old = format!("{lead}xy MIDDLE ab{lead}");
    let new = format!("{lead}xy ab{lead}");
    let splice = Splice::between(&old, &new);
    assert_eq!(splice.undo(&new).as_deref(), Some(old.as_str()));
    let edited = new.replacen("xy", "XY", 1);
    assert_eq!(
        splice.undo(&edited),
        Some(old.replacen("xy", "XY", 1)),
        "the text after still places it"
    );
}

#[test]
fn the_context_window_is_cut_at_64_bytes_even_inside_a_multibyte_character() {
    let euro = "\u{20ac}"; // three bytes
                           // Before the change: a window of 64 bytes starts inside a character and moves forward to
                           // the next boundary. The text far before the window was edited since, and `Ytail;` (the
                           // changed text and what follows it) also appears at the start, so only the window finds the
                           // right place.
    let prefix = format!("Ytail;{}kk", euro.repeat(40));
    let old = format!("{prefix}Xtail;");
    let new = format!("{prefix}Ytail;");
    let splice = Splice::between(&old, &new);
    // The 20th euro sign (bytes 63 to 66) holds the start of the window (byte 64) and was edited.
    let edit = |text: &str| {
        let mut parts: Vec<&str> = text.splitn(21, euro).collect();
        let rest = parts.pop().unwrap_or_default().to_owned();
        format!("{}e{rest}", parts.join(euro))
    };
    assert_eq!(splice.undo(&edit(&new)), Some(edit(&old)));
    // After the change: the window ends inside a character and moves back to the boundary. The
    // character just past the window was edited, and `A;Y` also appears at the end.
    let tail = format!("tail;{}A;Y", euro.repeat(40));
    let old = format!("A;X{tail}");
    let new = format!("A;Y{tail}");
    let splice = Splice::between(&old, &new);
    let mut parts: Vec<&str> = new.splitn(21, euro).collect();
    let edited_tail = parts.pop().unwrap_or_default().to_owned();
    let head = parts.join(euro);
    let current = format!("{head}e{edited_tail}");
    assert_ne!(current, new);
    let expected = current.replacen("A;Y", "A;X", 1);
    assert_eq!(splice.undo(&current), Some(expected));
}

#[test]
fn a_restored_deletion_uses_the_text_before_or_after_when_the_other_side_changed() {
    let before = "before-before-before-before-"; // 28 bytes, enough to place a deletion
    let after = "after-after-after-after-after";
    let old = format!("{before}MID{after}");
    let splice = Splice::between(&old, &format!("{before}{after}"));
    // Something sits where the deletion was: the text before places it.
    assert_eq!(
        splice.undo(&format!("{before}ZZ{after}")),
        Some(format!("{before}MIDZZ{after}"))
    );
    // The text before was edited: the text after places it.
    assert_eq!(
        splice.undo(&format!("edited-text{after}")),
        Some(format!("edited-textMID{after}"))
    );
    // The text after was edited: the text before places it.
    assert_eq!(
        splice.undo(&format!("{before}edited-text")),
        Some(format!("{before}MIDedited-text"))
    );
}
