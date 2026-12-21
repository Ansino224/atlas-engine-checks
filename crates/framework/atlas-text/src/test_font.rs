//! A deterministic builder of small valid TrueType fonts for tests (no third-party font file is
//! in the repository). The font has one glyph per listed character: capitals and digits are
//! squares, lower-case letters are right triangles, `o` is a rounded shape made of quadratic
//! curves, everything else a small box; the units per em are 1000 and the advances follow
//! [`TestFontSpec::advance_of`]. Tables: `head`, `hhea`, `maxp`, `hmtx`, `cmap` (format 4),
//! `loca`, `glyf`, `post`, `name`, `OS/2` and an optional `kern` pair table.

/// Units per em of every test font.
pub const UNITS_PER_EM: u16 = 1000; // fixed: the usual TrueType value and the unit of the golden numbers
/// Height of the square and triangle glyphs, in font units.
pub const GLYPH_HEIGHT: i16 = 700; // fixed: the outline height the golden coverage values are computed from
/// Distance of the outlines from the origin and from the advance edge, in font units.
pub const SIDE_BEARING: i16 = 100; // fixed: the side bearing the golden coverage values are computed from

/// What a test font looks like.
#[derive(Clone, Debug)]
pub struct TestFontSpec {
    /// Family name written in the `name` table.
    pub family: String,
    /// Weight class (`OS/2`), 400 regular, 700 bold.
    pub weight: u16,
    /// Width class (`OS/2`), 1 to 9, 5 normal.
    pub width_class: u16,
    /// Italic flag (`OS/2` and `head`).
    pub italic: bool,
    /// Ascent in font units (`hhea`, `OS/2`).
    pub ascent: i16,
    /// Descent in font units, negative.
    pub descent: i16,
    /// Line gap in font units.
    pub line_gap: i16,
    /// The characters that have a glyph, in any order (glyph ids follow the sorted order from 1).
    pub chars: Vec<char>,
    /// Kerning pairs `(left, right, adjustment in font units)`.
    pub kern: Vec<(char, char, i16)>,
}

impl Default for TestFontSpec {
    fn default() -> Self {
        let mut chars: Vec<char> = (' '..='~').collect();
        chars.extend([
            '\u{5d0}', '\u{5d1}', '\u{5d2}', '\u{4e00}', '\u{4e8c}', '\u{4e09}',
        ]);
        Self {
            family: "Atlas Test".to_owned(),
            weight: 400,
            width_class: 5,
            italic: false,
            ascent: 800,
            descent: -200,
            line_gap: 100,
            chars,
            kern: Vec::new(),
        }
    }
}

impl TestFontSpec {
    /// A default font with another family name.
    pub fn named(family: &str) -> Self {
        Self {
            family: family.to_owned(),
            ..Self::default()
        }
    }

    /// The advance of a character in font units: narrow for `i`, `l`, `.`, `,`, space and the
    /// hyphen, wide for `m` and `w`, a full em for the Han characters, 600 otherwise.
    pub fn advance_of(c: char) -> u16 {
        match c {
            'i' | 'l' | '.' | ',' | ' ' | '-' => 300,
            'm' | 'w' | 'M' | 'W' => 900,
            '\u{4e00}'..='\u{9fff}' => 1000,
            _ => 600,
        }
    }

    /// The font file.
    pub fn build(&self) -> Vec<u8> {
        build(self)
    }
}

fn be16(out: &mut Vec<u8>, v: u16) {
    out.extend_from_slice(&v.to_be_bytes());
}

fn be16s(out: &mut Vec<u8>, v: i16) {
    out.extend_from_slice(&v.to_be_bytes());
}

fn be32(out: &mut Vec<u8>, v: u32) {
    out.extend_from_slice(&v.to_be_bytes());
}

/// One glyph outline as points `(x, y, on_curve)`.
fn outline(c: char, advance: i16) -> Vec<(i16, i16, bool)> {
    let (l, r, h) = (SIDE_BEARING, advance - SIDE_BEARING, GLYPH_HEIGHT);
    match c {
        ' ' => Vec::new(),
        'o' => {
            // A rounded shape: four on-curve points and four off-curve corners.
            let (mx, my) = (l.midpoint(r), h / 2);
            vec![
                (mx, 0, true),
                (r, 0, false),
                (r, my, true),
                (r, h, false),
                (mx, h, true),
                (l, h, false),
                (l, my, true),
                (l, 0, false),
            ]
        }
        'a'..='z' => vec![(l, 0, true), (r, 0, true), (l, h, true)],
        'A'..='Z' | '0'..='9' | '\u{5d0}'..='\u{5d2}' | '\u{4e00}'..='\u{9fff}' => {
            vec![(l, 0, true), (r, 0, true), (r, h, true), (l, h, true)]
        }
        _ => vec![(l, 0, true), (r, 0, true), (r, 100, true), (l, 100, true)],
    }
}

/// A simple glyph description: contour count, bounding box, end points, flags and coordinates.
fn glyph_data(points: &[(i16, i16, bool)]) -> Vec<u8> {
    let mut g = Vec::new();
    if points.is_empty() {
        return g;
    }
    let min_x = points.iter().map(|p| p.0).min().unwrap_or(0);
    let max_x = points.iter().map(|p| p.0).max().unwrap_or(0);
    let min_y = points.iter().map(|p| p.1).min().unwrap_or(0);
    let max_y = points.iter().map(|p| p.1).max().unwrap_or(0);
    be16s(&mut g, 1);
    for v in [min_x, min_y, max_x, max_y] {
        be16s(&mut g, v);
    }
    be16(&mut g, (points.len() - 1) as u16);
    be16(&mut g, 0); // no instructions
    for p in points {
        g.push(u8::from(p.2)); // on-curve bit; x and y are 16-bit deltas
    }
    let mut prev = 0;
    for p in points {
        be16s(&mut g, p.0 - prev);
        prev = p.0;
    }
    prev = 0;
    for p in points {
        be16s(&mut g, p.1 - prev);
        prev = p.1;
    }
    while g.len() % 4 != 0 {
        g.push(0);
    }
    g
}

fn cmap_table(sorted: &[char]) -> Vec<u8> {
    // Segments of consecutive characters that also have consecutive glyph ids.
    let mut segs: Vec<(u16, u16, u16)> = Vec::new();
    for (i, c) in sorted.iter().enumerate() {
        let code = *c as u32 as u16;
        let gid = (i + 1) as u16;
        match segs.last_mut() {
            Some(s) if s.1 + 1 == code => s.1 = code,
            _ => segs.push((code, code, gid.wrapping_sub(code))),
        }
    }
    segs.push((0xFFFF, 0xFFFF, 1));
    let n = segs.len() as u16;
    let mut sub = Vec::new();
    be16(&mut sub, 4);
    be16(&mut sub, 16 + 8 * n);
    be16(&mut sub, 0);
    be16(&mut sub, n * 2);
    let mut search = 1u16;
    let mut log = 0u16;
    while search * 2 <= n {
        search *= 2;
        log += 1;
    }
    be16(&mut sub, search * 2);
    be16(&mut sub, log);
    be16(&mut sub, n * 2 - search * 2);
    for s in &segs {
        be16(&mut sub, s.1);
    }
    be16(&mut sub, 0);
    for s in &segs {
        be16(&mut sub, s.0);
    }
    for s in &segs {
        be16(&mut sub, s.2);
    }
    for _ in &segs {
        be16(&mut sub, 0);
    }
    let mut t = Vec::new();
    be16(&mut t, 0);
    be16(&mut t, 1);
    be16(&mut t, 3);
    be16(&mut t, 1);
    be32(&mut t, 12);
    t.extend_from_slice(&sub);
    t
}

fn name_table(family: &str, weight: u16, italic: bool) -> Vec<u8> {
    let style = match (weight >= 600, italic) {
        (false, false) => "Regular",
        (true, false) => "Bold",
        (false, true) => "Italic",
        (true, true) => "Bold Italic",
    };
    let full = format!("{family} {style}");
    let ps = format!("{}-{}", family.replace(' ', ""), style.replace(' ', ""));
    let records: [(u16, &str); 4] = [(1, family), (2, style), (4, &full), (6, &ps)];
    let mut strings = Vec::new();
    let mut recs = Vec::new();
    for (id, s) in records {
        let units: Vec<u8> = s.encode_utf16().flat_map(u16::to_be_bytes).collect();
        be16(&mut recs, 3);
        be16(&mut recs, 1);
        be16(&mut recs, 0x409);
        be16(&mut recs, id);
        be16(&mut recs, units.len() as u16);
        be16(&mut recs, strings.len() as u16);
        strings.extend_from_slice(&units);
    }
    let mut t = Vec::new();
    be16(&mut t, 0);
    be16(&mut t, 4);
    be16(&mut t, 6 + 4 * 12);
    t.extend_from_slice(&recs);
    t.extend_from_slice(&strings);
    t
}

fn kern_table(pairs: &[(u16, u16, i16)]) -> Vec<u8> {
    let mut t = Vec::new();
    be16(&mut t, 0);
    be16(&mut t, 1);
    be16(&mut t, 0);
    be16(&mut t, 14 + 6 * pairs.len() as u16);
    be16(&mut t, 1); // coverage: horizontal
    be16(&mut t, pairs.len() as u16);
    let mut search = 1u16;
    let mut log = 0u16;
    while search * 2 <= pairs.len() as u16 {
        search *= 2;
        log += 1;
    }
    be16(&mut t, search * 6);
    be16(&mut t, log);
    be16(&mut t, (pairs.len() as u16 * 6).saturating_sub(search * 6));
    for p in pairs {
        be16(&mut t, p.0);
        be16(&mut t, p.1);
        be16s(&mut t, p.2);
    }
    t
}

fn checksum(data: &[u8]) -> u32 {
    let mut sum = 0u32;
    for chunk in data.chunks(4) {
        let mut b = [0u8; 4];
        b[..chunk.len()].copy_from_slice(chunk);
        sum = sum.wrapping_add(u32::from_be_bytes(b));
    }
    sum
}

#[expect(
    clippy::too_many_lines,
    reason = "one table after another, in the order of the file"
)]
fn build(spec: &TestFontSpec) -> Vec<u8> {
    let mut sorted = spec.chars.clone();
    sorted.sort_unstable();
    sorted.dedup();
    let glyph_count = (sorted.len() + 1) as u16;
    let advance = |c: char| TestFontSpec::advance_of(c);

    // glyf, loca (long) and hmtx. Glyph 0 is the box drawn for missing characters.
    let mut glyf = Vec::new();
    let mut loca = Vec::new();
    let mut hmtx = Vec::new();
    let notdef = glyph_data(&[
        (50, 0, true),
        (550, 0, true),
        (550, 700, true),
        (50, 700, true),
    ]);
    be32(&mut loca, 0);
    glyf.extend_from_slice(&notdef);
    be32(&mut loca, glyf.len() as u32);
    be16(&mut hmtx, 600);
    be16s(&mut hmtx, 50);
    for c in &sorted {
        let adv = advance(*c);
        glyf.extend_from_slice(&glyph_data(&outline(*c, adv.cast_signed())));
        be32(&mut loca, glyf.len() as u32);
        be16(&mut hmtx, adv);
        be16s(&mut hmtx, SIDE_BEARING);
    }
    let max_adv = sorted
        .iter()
        .map(|c| advance(*c))
        .max()
        .unwrap_or(600)
        .max(600);

    let mut head = Vec::new();
    be32(&mut head, 0x0001_0000);
    be32(&mut head, 0x0001_0000);
    be32(&mut head, 0);
    be32(&mut head, 0x5F0F_3CF5);
    be16(&mut head, 0);
    be16(&mut head, UNITS_PER_EM);
    head.extend_from_slice(&[0; 16]); // created and modified
    for v in [0i16, -200, 1000, 900] {
        be16s(&mut head, v);
    }
    be16(&mut head, u16::from(spec.italic) << 1);
    be16(&mut head, 8);
    be16s(&mut head, 2);
    be16s(&mut head, 1); // long loca
    be16s(&mut head, 0);

    let mut hhea = Vec::new();
    be32(&mut hhea, 0x0001_0000);
    be16s(&mut hhea, spec.ascent);
    be16s(&mut hhea, spec.descent);
    be16s(&mut hhea, spec.line_gap);
    be16(&mut hhea, max_adv);
    be16s(&mut hhea, 0);
    be16s(&mut hhea, 0);
    be16s(&mut hhea, 1000);
    be16s(&mut hhea, 1);
    be16s(&mut hhea, 0);
    be16s(&mut hhea, 0);
    hhea.extend_from_slice(&[0; 8]);
    be16s(&mut hhea, 0);
    be16(&mut hhea, glyph_count);

    let mut maxp = Vec::new();
    be32(&mut maxp, 0x0001_0000);
    be16(&mut maxp, glyph_count);
    for v in [16u16, 2, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0] {
        be16(&mut maxp, v);
    }

    let mut os2 = Vec::new();
    be16(&mut os2, 4);
    be16s(&mut os2, 600);
    be16(&mut os2, spec.weight);
    be16(&mut os2, spec.width_class);
    be16(&mut os2, 0);
    for v in [650i16, 600, 0, 140, 650, 600, 0, 480, 50, 250] {
        be16s(&mut os2, v);
    }
    be16s(&mut os2, 0);
    os2.extend_from_slice(&[0; 10]); // panose
    os2.extend_from_slice(&[0; 16]); // unicode ranges
    os2.extend_from_slice(b"ATLS");
    let selection = u16::from(spec.italic) | if spec.weight >= 600 { 1 << 5 } else { 1 << 6 };
    be16(&mut os2, selection | (1 << 7));
    be16(&mut os2, sorted.first().map_or(0x20, |c| *c as u32 as u16));
    be16(&mut os2, 0x4e09);
    be16s(&mut os2, spec.ascent);
    be16s(&mut os2, spec.descent);
    be16s(&mut os2, spec.line_gap);
    be16(&mut os2, spec.ascent as u16);
    be16(&mut os2, spec.descent.unsigned_abs());
    be32(&mut os2, 0);
    be32(&mut os2, 0);
    be16s(&mut os2, 500);
    be16s(&mut os2, 700);
    be16(&mut os2, 0);
    be16(&mut os2, 0);
    be16(&mut os2, 0);

    let mut post = Vec::new();
    be32(&mut post, 0x0003_0000);
    post.extend_from_slice(&[0; 28]);

    let gid_of = |c: char| {
        sorted
            .iter()
            .position(|x| *x == c)
            .map_or(0, |i| (i + 1) as u16)
    };
    let mut pairs: Vec<(u16, u16, i16)> = spec
        .kern
        .iter()
        .map(|(a, b, v)| (gid_of(*a), gid_of(*b), *v))
        .collect();
    pairs.sort_unstable_by_key(|p| (p.0, p.1));

    let mut tables: Vec<([u8; 4], Vec<u8>)> = vec![
        (*b"OS/2", os2),
        (*b"cmap", cmap_table(&sorted)),
        (*b"glyf", glyf),
        (*b"head", head),
        (*b"hhea", hhea),
        (*b"hmtx", hmtx),
    ];
    if !pairs.is_empty() {
        tables.push((*b"kern", kern_table(&pairs)));
    }
    tables.push((*b"loca", loca));
    tables.push((*b"maxp", maxp));
    tables.push((*b"name", name_table(&spec.family, spec.weight, spec.italic)));
    tables.push((*b"post", post));

    let n = tables.len() as u16;
    let mut out = Vec::new();
    be32(&mut out, 0x0001_0000);
    be16(&mut out, n);
    let mut search = 1u16;
    let mut log = 0u16;
    while search * 2 <= n {
        search *= 2;
        log += 1;
    }
    be16(&mut out, search * 16);
    be16(&mut out, log);
    be16(&mut out, n * 16 - search * 16);
    let mut offset = 12 + 16 * u32::from(n);
    let mut body = Vec::new();
    for (tag, data) in &tables {
        out.extend_from_slice(tag);
        be32(&mut out, checksum(data));
        be32(&mut out, offset);
        be32(&mut out, data.len() as u32);
        body.extend_from_slice(data);
        while body.len() % 4 != 0 {
            body.push(0);
        }
        offset = 12 + 16 * u32::from(n) + body.len() as u32;
    }
    out.extend_from_slice(&body);
    out
}
