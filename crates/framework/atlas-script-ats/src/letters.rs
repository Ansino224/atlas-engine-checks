//! The letters of names (grammar section 2): those of any language, each written as one character.

/// The accents that make a letter of two characters, with the letters they join: a letter without
/// its accent, then the same with it. The code of the accent is in the first column.
const JOINED: [(char, &str); 13] = [
    ('\u{300}', "aàeèiìoòuùnǹAÀEÈIÌOÒUÙNǸ"), // lang-ignore: grave
    ('\u{301}', "aáeéiíoóuúyýcćnńsśzźAÁEÉIÍOÓUÚYÝCĆNŃSŚZŹ"), // lang-ignore: acute
    (
        '\u{302}',
        "aâeêiîoôuûcĉgĝhĥjĵsŝwŵyŷAÂEÊIÎOÔUÛCĈGĜHĤJĴSŜWŴYŶ",
    ), // lang-ignore: circumflex
    ('\u{303}', "aãnñoõiĩuũAÃNÑOÕIĨUŨ"),     // lang-ignore: tilde
    ('\u{304}', "aāeēiīoōuūAĀEĒIĪOŌUŪ"),     // lang-ignore: macron
    ('\u{306}', "aăgğuŭийAĂGĞUŬИЙ"),         // lang-ignore: breve
    ('\u{307}', "cċeėgġzżCĊEĖGĠIİZŻ"),       // lang-ignore: point
    ('\u{308}', "aäeëiïoöuüyÿеёіїAÄEËIÏOÖUÜYŸЕЁІЇ"), // lang-ignore: two points
    ('\u{30a}', "aåuůAÅUŮ"),                 // lang-ignore: ring
    ('\u{30b}', "oőuűOŐUŰ"),                 // lang-ignore: double acute
    ('\u{30c}', "cčdďeěnňrřsštťzžCČDĎEĚNŇRŘSŠTŤZŽ"), // lang-ignore: caron
    ('\u{327}', "cçsştţCÇSŞTŢ"),             // lang-ignore: cedilla
    ('\u{328}', "aąeęiįuųAĄEĘIĮUŲ"),         // lang-ignore: ogonek
]; // fixed: Unicode canonical composition, the letters of the languages written with Latin and Cyrillic

pub(crate) fn begins_name(c: char) -> bool {
    c.is_alphabetic() || c == '_'
}

/// What may follow in a name, a loose accent included: [`is_accent`] then reports it.
pub(crate) fn continues_name(c: char) -> bool {
    begins_name(c) || c.is_ascii_digit() || is_accent(c) || is_sign_of_script(c)
}

/// An accent that joins the letter before it and so makes a letter of two characters.
pub(crate) fn is_accent(c: char) -> bool {
    matches!(c, '\u{300}'..='\u{36f}' | '\u{1ab0}'..='\u{1aff}' | '\u{1dc0}'..='\u{1dff}'
        | '\u{20d0}'..='\u{20ff}' | '\u{3099}' | '\u{309a}' | '\u{fe20}'..='\u{fe2f}')
}

/// The signs without which words of some scripts cannot be written and that Unicode does not call
/// letters: the virama of the scripts of India and its neighbours, and the tones of Thai and Lao.
fn is_sign_of_script(c: char) -> bool {
    matches!(c, '\u{93c}' | '\u{94d}' | '\u{9bc}' | '\u{9cd}' | '\u{a3c}' | '\u{a4d}' | '\u{abc}'
        | '\u{acd}' | '\u{b3c}' | '\u{b4d}' | '\u{bcd}' | '\u{c4d}' | '\u{cbc}' | '\u{ccd}'
        | '\u{d4d}' | '\u{dca}' | '\u{e47}'..='\u{e4e}' | '\u{ec8}'..='\u{ecd}' | '\u{1037}'
        | '\u{1039}' | '\u{103a}' | '\u{17d2}')
}

/// The name with every letter as one character, or `None` when one has no such form.
pub(crate) fn join_accents(name: &str) -> Option<String> {
    let mut out = String::with_capacity(name.len());
    for c in name.chars() {
        if is_accent(c) {
            let joined = joined(out.pop()?, c)?;
            out.push(joined);
        } else {
            out.push(c);
        }
    }
    Some(out)
}

fn joined(letter: char, accent: char) -> Option<char> {
    let (_, letters) = JOINED.iter().find(|(mark, _)| *mark == accent)?;
    let mut letters = letters.chars();
    while let (Some(plain), Some(joined)) = (letters.next(), letters.next()) {
        if plain == letter {
            return Some(joined);
        }
    }
    None
}
