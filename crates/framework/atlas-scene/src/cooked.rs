//! The cooked scene (TG-13, T-60): a flattened scene as one little-endian array per column, which
//! a run loads without reading text and without computing its first transform pass.
//!
//! ```text
//! offset  size  what
//! 0       8     the mark `ATLSCENE`
//! 8       4     version
//! 12      4     bytes of a number of the world matrices (8 or 4), 0 when there are none
//! 16      32    the key: what the scene was made from (the caller's hash of the source)
//! 48      4     rows
//! 52      12    zero
//! 64      ...   the sections, each its size (u64) and its bytes:
//!               identifiers  one size (u8) per row, then the identifiers
//!               transforms   count, the rows that have one (u32, ascending), then 10 numbers (f64)
//!                            per transform: position, rotation, scale, as the scene writes them
//!               parents      the row of the parent of each row (u32), all ones for none
//!               texts        the names and short texts of the values (see `cooked_value`)
//!               components   count, then per component, by name: its name (u32, a text), count, its
//!                            rows (u32, ascending), the size of its values (u64) and the values
//!               rest         the other fields of the document, as one struct
//!               matrices     16 numbers per transform, in the order of the transforms
//! ```
//!
//! - The text stays the source. [`cook_scene`] refuses what the text path refuses, with the same
//!   codes, and [`CookedScene::spawn`] makes the same world: the same entities in the same order with
//!   the same components, and the matrices the first [`propagate`] would write.
//! - The transforms are the numbers of the document (`f64`), so a build of another precision makes the
//!   same local transforms from them as from the text. The matrices are of the precision of the
//!   build that cooked; a build of the other one leaves them, and its first pass computes its own.
//! - The bytes are untrusted: every size and row is checked against the bytes there are before it
//!   is used, nothing is reserved for a count that the bytes do not cover, and nothing is spawned
//!   before everything the registry builds was read. A matrix that is not the product it should be
//!   does no harm: the first pass finds it ([`crate::propagate_if_changed`]).

use std::collections::{BTreeMap, BTreeSet, HashSet}; // api-style: allow(hash) the identifiers seen, never iterated

use atlas_core::{bail, err, AtlasError, Result};
use atlas_ecs::{Entity, World};
use atlas_format::errors::NEWER_VERSION;
use atlas_format::StableId;
use atlas_math::{Mat4, Real};
use atlas_reflect::Value;

use crate::cooked_value::{small, Reader, Texts};
use crate::errors::{BAD_COMPONENT, COOKED_SCENE_STALE};
use crate::flatten::{Flat, FlatEntity};
use crate::grouping::check_folder_transform;
use crate::hierarchy::{propagate, LocalTransform, WorldMatrix};
use crate::registry::{
    bad_transform, parent_links, transform_numbers, transform_of, Bare, Pending, Registry,
    TransformNumbers, IDENTITY,
};
use crate::spawn::Rows;

/// The version of the cooked scene this build writes and the only one it reads: a scene of another
/// one is cooked again from its text.
pub const COOKED_SCENE_VERSION: u32 = 1; // fixed: raised with a fixture and a pack version
/// The first bytes of a cooked scene.
const MARK: [u8; 8] = *b"ATLSCENE"; // fixed: the layout above
/// The zero bytes at the end of the header.
const PADDING: usize = 12; // fixed: the layout above
/// Where the header says the size of a matrix number.
const NUMBER_AT: usize = 12; // fixed: the layout above
/// Bytes of a matrix number of this build.
const NUMBER: usize = size_of::<Real>(); // fixed: f64, or f32 with `precision-f32`
/// Bytes of a transform.
const TRANSFORM: usize = 80; // fixed: ten f64
/// Bytes of a matrix of this build.
const MATRIX: usize = 16 * NUMBER; // fixed: sixteen numbers
/// No row.
const NONE: u32 = u32::MAX; // fixed: the layout above

/// Writes a section: its size, then its bytes.
fn put_section(out: &mut Vec<u8>, bytes: &[u8]) {
    out.extend_from_slice(&(bytes.len() as u64).to_le_bytes());
    out.extend_from_slice(bytes);
}

/// The columns of a table while they are written.
#[derive(Default)]
struct Columns<'f> {
    /// The sizes of the identifiers, and the identifiers.
    ids: (Vec<u8>, Vec<u8>),
    /// The rows that have a transform, and the transforms.
    transforms: (Vec<u8>, Vec<u8>),
    /// The rows and the values of each component.
    components: BTreeMap<&'f str, (Vec<u32>, Vec<u8>)>,
    texts: Texts<'f>,
}

impl<'f> Columns<'f> {
    /// Adds the row of `entity`.
    fn add(&mut self, row: u32, entity: &'f FlatEntity) -> Result<()> {
        let id = entity.id.as_str().as_bytes();
        let size = u8::try_from(id.len())
            .map_err(|_| AtlasError::Internal("an identifier has at most 25 bytes".to_owned()))?;
        self.ids.0.push(size);
        self.ids.1.extend_from_slice(id);
        let has = |kind: &str| entity.fields.iter().any(|(name, _)| name == kind);
        let folder = has("Folder");
        // A Folder or a Group always has a transform (GR-1), as in `Registry::build_row`.
        let mut numbers: Option<TransformNumbers> = (folder || has("Group")).then_some(IDENTITY);
        let mut seen: BTreeSet<&str> = BTreeSet::new();
        for (name, value) in &entity.fields {
            if name == "id" {
                continue;
            }
            if !seen.insert(name) {
                bail!(
                    BAD_COMPONENT,
                    entity = entity.id.as_str(),
                    component = name,
                    reason = "the field appears twice"
                );
            }
            if name == "transform" {
                let read = transform_numbers(&entity.id, value)?;
                let local = transform_of(&read)
                    .map_err(|(field, reason)| bad_transform(&entity.id, field, reason))?;
                if folder {
                    check_folder_transform(entity.id.as_str(), &local.0)?;
                }
                numbers = Some(read);
            } else {
                let (rows, values) = self.components.entry(name).or_default();
                rows.push(row);
                self.texts.put(value, values)?;
            }
        }
        if let Some(numbers) = numbers {
            self.transforms.0.extend_from_slice(&row.to_le_bytes());
            for number in numbers {
                self.transforms.1.extend_from_slice(&number.to_le_bytes());
            }
        }
        Ok(())
    }

    /// The bytes of the components.
    fn components(&mut self) -> Result<Vec<u8>> {
        let mut out = small(self.components.len())?.to_le_bytes().to_vec();
        for (name, (rows, values)) in &self.components {
            out.extend_from_slice(&self.texts.of(name)?.to_le_bytes());
            out.extend_from_slice(&small(rows.len())?.to_le_bytes());
            for row in rows {
                out.extend_from_slice(&row.to_le_bytes());
            }
            put_section(&mut out, values);
        }
        Ok(out)
    }
}

/// The cooked form of the flattened scene `flat`: the same table always gives the same bytes. `rest`
/// are the fields of the document besides its entities, relations and instances, for
/// [`CookedScene::document`]; `key` is the hash of what the scene was made from (its text and the
/// prefabs it was flattened with), which [`CookedScene::open`] asks for again. Of the relations only
/// `parent` is kept, the one a spawn reads.
///
/// # Errors
/// What [`crate::spawn_flat_registered`] refuses in a transform or a parent relation
/// (`ATL-SCENE-0013`, `0014`, `0017`, `0019`), and a cycle of parents (`0001`).
pub fn cook_scene(flat: &Flat, rest: &[(String, Value)], key: &[u8; 32]) -> Result<Vec<u8>> {
    atlas_profile::zone!("scene.cook");
    let mut columns = Columns::default();
    for (row, entity) in flat.entities.iter().enumerate() {
        columns.add(small(row)?, entity)?;
    }
    let mut rest_bytes = Vec::new();
    columns.texts.put_fields(rest, &mut rest_bytes)?;
    let components = columns.components()?;
    let mut parents = Vec::with_capacity(flat.entities.len() * size_of::<u32>());
    for link in parent_links(flat)? {
        let row = link.map_or(Ok(NONE), small)?;
        parents.extend_from_slice(&row.to_le_bytes());
    }

    let mut out = Vec::new();
    out.extend_from_slice(&MARK);
    out.extend_from_slice(&COOKED_SCENE_VERSION.to_le_bytes());
    out.extend_from_slice(&0_u32.to_le_bytes());
    out.extend_from_slice(key);
    out.extend_from_slice(&small(flat.entities.len())?.to_le_bytes());
    out.extend_from_slice(&[0; PADDING]);
    let Columns {
        ids: (mut ids, names),
        transforms: (rows, numbers),
        texts,
        ..
    } = columns;
    ids.extend_from_slice(&names);
    put_section(&mut out, &ids);
    let mut transforms = small(rows.len() / size_of::<u32>())?.to_le_bytes().to_vec();
    transforms.extend_from_slice(&rows);
    transforms.extend_from_slice(&numbers);
    put_section(&mut out, &transforms);
    put_section(&mut out, &parents);
    put_section(&mut out, &texts.bytes()?);
    put_section(&mut out, &components);
    put_section(&mut out, &rest_bytes);
    let end = out.len();
    put_section(&mut out, &[]);

    // The matrices are those of a world this very file spawns.
    if let Some(matrices) = matrices_of(&CookedScene::open("(cook)", &out, key)?)? {
        out.truncate(end);
        put_section(&mut out, &matrices);
        let number = small(NUMBER)?.to_le_bytes();
        out[NUMBER_AT..NUMBER_AT + number.len()].copy_from_slice(&number);
    }
    Ok(out)
}

/// The world matrices of the transforms of `scene`, as bytes; `None` when a transform is not finite
/// in this precision, which only the pass of a run can report.
fn matrices_of(scene: &CookedScene<'_>) -> Result<Option<Vec<u8>>> {
    let mut world = World::new();
    let entities = scene.spawn(&mut world, &Registry::new())?;
    if !propagate(&mut world)?.non_finite.is_empty() {
        return Ok(None);
    }
    let mut out = Vec::with_capacity(scene.transforms.len() / TRANSFORM * MATRIX);
    for entity in entities {
        if let Some(matrix) = world.get::<WorldMatrix>(entity) {
            for number in matrix.0.to_cols_array() {
                out.extend_from_slice(&number.to_le_bytes());
            }
        }
    }
    Ok(Some(out))
}

/// The component of some rows.
struct Column<'a> {
    name: &'a str,
    /// Its rows, checked and ascending.
    rows: &'a [u8],
    values: &'a [u8],
}

/// A cooked scene whose columns were checked, ready to spawn.
pub struct CookedScene<'a> {
    file: &'a str,
    ids: Vec<StableId>,
    /// Where the transform of each row is, [`NONE`] for a row without one.
    place: Vec<u32>,
    transforms: &'a [u8],
    parents: &'a [u8],
    /// Empty when the file has none or they are of the other precision.
    matrices: &'a [u8],
    texts: Vec<&'a str>,
    components: Vec<Column<'a>>,
    rest: &'a [u8],
}

impl std::fmt::Debug for CookedScene<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CookedScene")
            .field("file", &self.file)
            .field("entities", &self.ids.len())
            .finish_non_exhaustive()
    }
}

/// The numbers of 4 bytes of a column of rows.
fn rows_of(bytes: &[u8]) -> impl Iterator<Item = u32> + '_ {
    bytes.as_chunks().0.iter().map(|v| u32::from_le_bytes(*v))
}

/// The next `count` rows of `r`: ascending and under `entities`.
fn read_rows<'a>(r: &mut Reader<'a>, count: usize, entities: usize) -> Result<&'a [u8]> {
    let size = count
        .checked_mul(size_of::<u32>())
        .ok_or_else(|| r.damaged("it ends early"))?;
    let rows = r.take(size)?;
    let mut next = 0;
    for row in rows_of(rows) {
        if row < next || row as usize >= entities {
            return Err(r.damaged("the rows of a column are not rows of the scene in order"));
        }
        next = row + 1;
    }
    Ok(rows)
}

/// The identifiers of the section `r`, each of one row.
fn read_ids(mut r: Reader<'_>, entities: usize) -> Result<Vec<StableId>> {
    let sizes = r.take(entities)?;
    let mut ids = Vec::with_capacity(entities);
    let mut seen = HashSet::with_capacity(entities);
    for size in sizes {
        let text = r.take(usize::from(*size))?;
        let id = std::str::from_utf8(text)
            .ok()
            .and_then(|text| StableId::parse(text).ok())
            .ok_or_else(|| r.damaged("an identifier is not valid"))?;
        if !seen.insert(text) {
            return Err(r.damaged(format!("the identifier `{}` is there twice", id.as_str())));
        }
        ids.push(id);
    }
    r.end("the column of the identifiers")?;
    Ok(ids)
}

/// The place of the transform of each row and the numbers of the transforms.
fn read_transforms(mut r: Reader<'_>, entities: usize) -> Result<(Vec<u32>, &[u8])> {
    let count = r.count()?;
    let rows = read_rows(&mut r, count, entities)?;
    let numbers = r.bytes;
    if count.checked_mul(TRANSFORM) != Some(numbers.len()) {
        return Err(r.damaged("the transforms are not as many as their rows"));
    }
    for numbers in numbers.as_chunks().0 {
        let numbers = numbers_of(numbers);
        if !numbers.iter().all(|n| n.is_finite()) {
            return Err(r.damaged("a transform is not finite"));
        }
        transform_of(&numbers).map_err(|(_, reason)| r.damaged(reason))?;
    }
    let mut place = vec![NONE; entities];
    for (at, row) in rows_of(rows).enumerate() {
        place[row as usize] = small(at)?;
    }
    Ok((place, numbers))
}

/// The ten numbers of a transform.
fn numbers_of(bytes: &[u8; TRANSFORM]) -> TransformNumbers {
    let mut numbers = IDENTITY;
    for (number, bytes) in numbers.iter_mut().zip(bytes.as_chunks().0) {
        *number = f64::from_le_bytes(*bytes);
    }
    numbers
}

/// The columns of the components.
fn read_components<'a>(
    mut r: Reader<'a>,
    texts: &[&'a str],
    entities: usize,
) -> Result<Vec<Column<'a>>> {
    let mut components: Vec<Column<'a>> = Vec::new();
    for _ in 0..r.count()? {
        let name = r.text(texts)?;
        if components.last().is_some_and(|last| last.name >= name) {
            return Err(r.damaged("its components are not in the order of their names"));
        }
        let count = r.count()?;
        let rows = read_rows(&mut r, count, entities)?;
        let values = r.section()?.bytes;
        components.push(Column { name, rows, values });
    }
    r.end("the last component")?;
    Ok(components)
}

impl<'a> CookedScene<'a> {
    /// Checks the cooked scene `bytes` (named `file` in errors) made from the source whose hash is
    /// `key`.
    ///
    /// # Errors
    /// `ATL-SCENE-0029` for another source or an older version, `ATL-SCENE-0028` for a damaged file and
    /// `ATL-FORMAT-0007` for a newer version; the caller still has the text to load.
    pub fn open(file: &'a str, bytes: &'a [u8], key: &[u8; 32]) -> Result<Self> {
        atlas_profile::zone!("scene.open_cooked");
        let mut r = Reader { file, bytes };
        if r.array()? != MARK {
            return Err(r.damaged("it does not start with the mark of a cooked scene"));
        }
        let version = r.array().map(u32::from_le_bytes)?;
        if version > COOKED_SCENE_VERSION {
            return Err(err!(
                NEWER_VERSION,
                file = file,
                found = version,
                supported = COOKED_SCENE_VERSION
            ));
        }
        let number = r.count()?;
        let made_from: [u8; 32] = r.array()?;
        let entities = r.count()?;
        if version == 0 || r.array()? != [0; PADDING] {
            return Err(r.damaged("its header is not one an engine writes"));
        }
        // One of an older version is made again too, as one of another source.
        if version != COOKED_SCENE_VERSION || made_from != *key {
            return Err(err!(COOKED_SCENE_STALE, file = file));
        }
        let ids = read_ids(r.section()?, entities)?;
        let (place, transforms) = read_transforms(r.section()?, entities)?;
        let parents = r.section()?.bytes;
        if entities.checked_mul(size_of::<u32>()) != Some(parents.len())
            || !rows_of(parents).all(|row| row == NONE || (row as usize) < entities)
        {
            return Err(r.damaged("a parent is not a row of the scene"));
        }
        let texts = r.section()?.texts()?;
        let components = read_components(r.section()?, &texts, entities)?;
        let rest = r.section()?.bytes;
        let matrices = r.section()?.bytes;
        r.end("the file")?;
        let placed = transforms.len() / TRANSFORM;
        let fits = match number {
            0 => matrices.is_empty(),
            4 | 8 => placed.checked_mul(16 * number) == Some(matrices.len()),
            _ => false,
        };
        if !fits {
            return Err(r.damaged("the matrices are not as many as the transforms"));
        }
        Ok(Self {
            file,
            ids,
            place,
            transforms,
            parents,
            matrices: if number == NUMBER { matrices } else { &[] },
            texts,
            components,
            rest,
        })
    }

    /// Spawns one entity per row, in table order, as [`crate::spawn_flat_registered`] does of the
    /// flattened scene, with the world matrices already there; a component `registry` does not
    /// have is left for [`CookedScene::document`]. Nothing is spawned on an error.
    ///
    /// # Errors
    /// `ATL-SCENE-0013` to `0015` for a component that does not fit its registered type,
    /// `ATL-SCENE-0028` for a value that does not read.
    pub fn spawn(&self, world: &mut World, registry: &Registry) -> Result<Vec<Entity>> {
        atlas_profile::zone!("scene.spawn_cooked");
        let mut built: Vec<(usize, Pending)> = Vec::new();
        for column in self.components.iter().filter(|c| registry.knows(c.name)) {
            self.each(column, |row, value| {
                if let Some(part) = registry.build(column.name, &self.ids[row], &value) {
                    built.push((row, part?));
                }
                Ok(())
            })?;
        }
        let rows = Rows {
            scene: self,
            entities: world.next_entities(self.ids.len()),
        };
        registry.spawn_rows(world, &rows)?;
        let entities = rows.entities;
        let mut filled: Vec<Entity> = Vec::new();
        for (row, part) in built {
            part(world, Some(entities[row]))?;
            if !registry.names_entities() && !self.is_placed(row) {
                filled.push(entities[row]);
            }
        }
        // Such a row got `Bare` to exist before its components did.
        for entity in filled {
            world.remove::<Bare>(entity);
        }
        Ok(entities)
    }

    /// The document of the scene as a run reads it: its own fields, and under `entities` the rows
    /// with a component `keep` takes by name (what is drawn and lit, which no registry builds), each
    /// with its `id` and those components.
    ///
    /// # Errors
    /// `ATL-SCENE-0028` for a value that does not read.
    pub fn document(&self, keep: impl Fn(&str) -> bool) -> Result<Value> {
        let mut rest = self.reader(self.rest);
        let Value::Struct(mut fields) = rest.value(&self.texts)? else {
            return Err(rest.damaged("the fields of the document are not a struct"));
        };
        rest.end("the last field of the document")?;
        let mut rows: BTreeMap<usize, Vec<(String, Value)>> = BTreeMap::new();
        for column in self.components.iter().filter(|c| keep(c.name)) {
            self.each(column, |row, value| {
                rows.entry(row)
                    .or_insert_with(|| {
                        let id = self.ids[row].as_str().to_owned();
                        vec![("id".to_owned(), Value::Str(id))]
                    })
                    .push((column.name.to_owned(), value));
                Ok(())
            })?;
        }
        let rows = rows.into_values().map(Value::Struct).collect();
        fields.push(("entities".to_owned(), Value::List(rows)));
        Ok(Value::Struct(fields))
    }

    /// A reader of `bytes`, a part of the file.
    fn reader(&self, bytes: &'a [u8]) -> Reader<'a> {
        Reader {
            file: self.file,
            bytes,
        }
    }

    /// Reads the values of `column`, each with its row.
    fn each(
        &self,
        column: &Column<'a>,
        mut take: impl FnMut(usize, Value) -> Result<()>,
    ) -> Result<()> {
        let mut values = self.reader(column.values);
        for row in rows_of(column.rows) {
            let value = values.value(&self.texts)?;
            take(row as usize, value)?;
        }
        values.end("a component")
    }

    /// The identifier of a row.
    pub(crate) fn id(&self, row: usize) -> &StableId {
        &self.ids[row]
    }

    /// Whether a row has a transform.
    pub(crate) fn is_placed(&self, row: usize) -> bool {
        self.place[row] != NONE
    }

    /// Whether the rows with a transform have their world matrix.
    pub(crate) fn has_matrices(&self) -> bool {
        !self.matrices.is_empty()
    }

    /// The local transform of a row that has one; [`CookedScene::open`] checked its numbers.
    pub(crate) fn local(&self, row: usize) -> LocalTransform {
        let all = self.transforms.as_chunks().0;
        all.get(self.place[row] as usize)
            .and_then(|bytes| transform_of(&numbers_of(bytes)).ok())
            .unwrap_or_default()
    }

    /// The world matrix of a row that has a transform.
    pub(crate) fn matrix(&self, row: usize) -> WorldMatrix {
        let all = self.matrices.as_chunks::<MATRIX>().0;
        let mut cols = Mat4::IDENTITY.to_cols_array();
        if let Some(bytes) = all.get(self.place[row] as usize) {
            for (number, bytes) in cols.iter_mut().zip(bytes.as_chunks().0) {
                *number = Real::from_le_bytes(*bytes);
            }
        }
        WorldMatrix(Mat4::from_cols_array(&cols))
    }

    /// The row of the parent of a row.
    pub(crate) fn parent(&self, row: usize) -> Option<usize> {
        let parent = self.parents.as_chunks().0.get(row);
        parent
            .map(|v| u32::from_le_bytes(*v))
            .filter(|&v| v != NONE)
            .map(|v| v as usize)
    }
}
