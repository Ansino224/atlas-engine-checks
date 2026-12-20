//! A small glob matcher for repository paths (`/` separated): `*` matches within one path
//! segment, `**` matches across segments (including none), `?` one character.

/// True when `path` matches `pattern`.
pub fn matches(pattern: &str, path: &str) -> bool {
    let pattern: Vec<char> = pattern.chars().collect();
    let path: Vec<char> = path.chars().collect();
    walk(&pattern, &path)
}

fn walk(pattern: &[char], path: &[char]) -> bool {
    match pattern.split_first() {
        None => path.is_empty(),
        Some(('*', rest)) => {
            if let Some(('*', after)) = rest.split_first() {
                // `**`: any text, also across `/`; a following `/` may match nothing (`a/**/b`).
                let after = after.strip_prefix(&['/']).unwrap_or(after);
                (0..=path.len()).any(|skip| walk(after, &path[skip..]))
            } else {
                let limit = path.iter().position(|c| *c == '/').unwrap_or(path.len());
                (0..=limit).any(|skip| walk(rest, &path[skip..]))
            }
        }
        Some(('?', rest)) => path
            .split_first()
            .is_some_and(|(c, tail)| *c != '/' && walk(rest, tail)),
        Some((c, rest)) => path
            .split_first()
            .is_some_and(|(p, tail)| p == c && walk(rest, tail)),
    }
}
