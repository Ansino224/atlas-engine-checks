//! The names of the engine in a file (grammar page, section 12), and the nearest name to a wrong
//! one.

use atlas_lang::Type;

use crate::tree::{Keep, Ty};

/// The types of a value.
pub(super) const KEPT: [(&str, Ty); 5] = [
    ("int", Ty::Int),
    ("float", Ty::Float),
    ("bool", Ty::Bool),
    ("text", Ty::Text),
    ("u64", Ty::U64),
]; // fixed: grammar page, section 4

const fn small(from: i64, span: u64) -> Keep {
    Keep {
        ir: if from < 0 { Type::I32 } else { Type::U32 },
        range: Some((from, span)),
    }
}

/// The types that only say how a number is kept.
pub(super) const STORAGE: [(&str, Keep); 7] = [
    ("i8", small(-128, 255)),
    ("i16", small(-32_768, 65_535)),
    ("i32", small(-2_147_483_648, 4_294_967_295)),
    ("u8", small(0, 255)),
    ("u16", small(0, 65_535)),
    ("u32", small(0, 4_294_967_295)),
    (
        "f32",
        Keep {
            ir: Type::F32,
            range: None,
        },
    ),
]; // fixed: grammar page, section 4

/// The short names of engine calls and the grouped ones they stand for.
pub(super) const SHORT: [(&str, &str); 13] = [
    ("spawn", "scene.spawn"),
    ("despawn", "scene.despawn"),
    ("play", "sound.play"),
    ("log", "log.info"),
    ("abs", "math.abs"),
    ("min", "math.min"),
    ("max", "math.max"),
    ("clamp", "math.clamp"),
    ("sqrt", "math.sqrt"),
    ("pow", "math.pow"),
    ("sin", "math.sin"),
    ("cos", "math.cos"),
    ("tan", "math.tan"),
]; // fixed: grammar page, section 12

/// The short names that no call answers yet, with the package that brings each.
pub(super) const SHORT_LATER: [(&str, &str); 11] = [
    ("near", "SRT-8"),
    ("nearest", "SRT-8"),
    ("all", "ATS-11"),
    ("count", "ATS-11"),
    ("find", "ATS-11"),
    ("sum", "SRT-17"),
    ("average", "SRT-17"),
    ("lowest", "SRT-17"),
    ("highest", "SRT-17"),
    ("is_near", "ATS-20"),
    ("lerp", "ATS-20"),
]; // fixed: grammar page, section 12, and the packages page

/// The calls that turn one number into another.
pub(super) const ROUNDS: [&str; 4] = ["int", "floor", "ceil", "round"]; // fixed: grammar 7.2

/// The other words that mean the same in every file.
const WORDS: [&str; 6] = ["dt", "entity", "range", "float", "bool", "u64"]; // fixed: grammar page

/// Whether a file may not give `name` a meaning of its own.
pub(super) fn is_engine_name(name: &str) -> bool {
    WORDS.contains(&name)
        || ROUNDS.contains(&name)
        || SHORT.iter().any(|(short, _)| *short == name)
        || SHORT_LATER.iter().any(|(short, _)| *short == name)
}

/// The question that ends a message about the unknown `name`, and the name it asks for: the
/// nearest of `known`, when one is near.
pub(super) fn guess<'n>(
    name: &str,
    known: impl Iterator<Item = &'n str>,
) -> (String, Option<&'n str>) {
    let far = |other: &str| changes(&name.to_lowercase(), &other.to_lowercase());
    // One wrong letter in three may be a slip; more, or one of two, is another word.
    let most = match name.chars().count() {
        0..=2 => 0,
        letters => letters.div_ceil(3),
    };
    let best = known
        .map(|other| (far(other), other))
        .filter(|(far, _)| *far <= most)
        .min();
    match best {
        Some((_, other)) => (format!(". Did you mean `{other}`?"), Some(other)),
        None => (String::new(), None),
    }
}

/// How many letters must be put, taken out, changed or swapped with the next to make `a` of `b`.
fn changes(a: &str, b: &str) -> usize {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    // The rows for one and two letters less of `a`, which a swap looks back to.
    let mut before: Vec<usize> = Vec::new();
    let mut last: Vec<usize> = (0..=b.len()).collect();
    for (i, letter) in a.iter().enumerate() {
        let mut row = vec![i + 1];
        for (j, other) in b.iter().enumerate() {
            let mut fewest = (last[j] + usize::from(letter != other))
                .min(last[j + 1] + 1)
                .min(row[j] + 1);
            if i > 0 && j > 0 && *letter == b[j - 1] && a[i - 1] == *other {
                fewest = fewest.min(before[j - 1] + 1);
            }
            row.push(fewest);
        }
        before = std::mem::replace(&mut last, row);
    }
    last[b.len()]
}

#[cfg(test)]
mod tests {
    use super::{changes, guess};

    #[test]
    fn a_guess_is_near_or_none() {
        for (a, b, n) in [
            ("", "", 0),
            ("abc", "abc", 0),
            ("speed", "sped", 1),
            ("sped", "speed", 1),
            ("seped", "speed", 1),
            ("spaed", "speed", 1),
            ("on", "no", 1),
            ("abc", "", 3),
            ("abcd", "badc", 2),
        ] {
            assert_eq!(changes(a, b), n, "{a} {b}");
        }
        let names = ["position", "speed", "on"];
        let of = |name| guess(name, names.into_iter()).1;
        assert_eq!(of("postion"), Some("position"));
        assert_eq!(of("Speed"), Some("speed"));
        assert_eq!((of("height"), of("no"), of("f")), (None, None, None));
        assert_eq!((of("ON"), of("onn")), (Some("on"), Some("on")));
        let both = guess("spee", names.into_iter()).0;
        assert_eq!(both, ". Did you mean `speed`?");
    }
}
