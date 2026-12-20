//! One open scene document: its text (kept byte for byte), its parsed index, a revision and what
//! changed in each revision. Edits are made on the text by [`crate::scene_edit`]; every edit
//! comes back through [`SceneDoc::commit`], which reads the new text again before it is kept.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use atlas_core::{err, Result};
use atlas_format::{index_ids, parse, Limits, StableId};
use atlas_history::Hash;
use atlas_reflect::Value;

use crate::changes::{Change, ChangeLog, Note};
use crate::disk::Stamp;
use crate::errors::BAD_SCENE;
use crate::splice::Splice;

/// The version of scene documents this build reads (`//! atlas scene 1`); a newer file is
/// refused. A scene is a prefab document, so it equals `atlas_scene::PREFAB_VERSION`.
pub const SCENE_VERSION: u32 = 1; // fixed: the scene schema version; a change is a format upgrade

/// Most removed entities remembered for `since` reads.
const REMOVED_KEPT: usize = 10_000; // fixed: bounds the memory of a long session

/// The relation kind that gives an entity its parent.
pub(crate) const PARENT: &str = "parent";

/// One entity of the scene.
#[derive(Clone, Debug, PartialEq)]
pub struct EntityRow {
    /// The stable identifier.
    pub id: String,
    /// The `name` field.
    pub name: Option<String>,
    /// The parent, from the `parent` relation.
    pub parent: Option<String>,
    /// Every other field, in file order.
    pub fields: Vec<(String, Value)>,
}

/// A relation as written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Relation {
    pub(crate) kind: String,
    pub(crate) from: String,
    pub(crate) to: String,
}

/// What the text says, in file order.
#[derive(Clone, Debug, Default)]
pub(crate) struct Index {
    pub(crate) entities: Vec<EntityRow>,
    pub(crate) relations: Vec<Relation>,
    pub(crate) has_entities: bool,
    pub(crate) has_relations: bool,
}

fn bad(file: &str, reason: impl std::fmt::Display) -> atlas_core::AtlasError {
    err!(BAD_SCENE, scene = file, reason = reason)
}

fn text_of<'a>(file: &str, place: &str, value: Option<&'a Value>) -> Result<&'a str> {
    match value {
        Some(Value::Str(text)) => Ok(text),
        _ => Err(bad(file, format!("{place} must be a text"))),
    }
}

impl Index {
    pub(crate) fn parse(file: &str, text: &str, limits: &Limits) -> Result<Self> {
        let document = parse(file, text, limits)?;
        document.expect_version(file, SCENE_VERSION)?;
        if document.header.doc_type != "scene" {
            return Err(bad(
                file,
                format!(
                    "the document type is `{}`, not `scene`",
                    document.header.doc_type
                ),
            ));
        }
        Self::of(file, &document.value)
    }

    /// The entities and relations of a document's content.
    pub(crate) fn of(file: &str, value: &Value) -> Result<Self> {
        let Value::Struct(top) = value else {
            return Err(bad(file, "the content must be a struct"));
        };
        index_ids(file, value)?;
        let mut index = Self::default();
        for (name, value) in top {
            match (name.as_str(), value) {
                ("entities", Value::List(items)) => {
                    index.has_entities = true;
                    for (at, item) in items.iter().enumerate() {
                        index.entities.push(read_entity(file, at, item)?);
                    }
                }
                ("relations", Value::List(items)) => {
                    index.has_relations = true;
                    for (at, item) in items.iter().enumerate() {
                        index.relations.push(read_relation(file, at, item)?);
                    }
                }
                ("entities" | "relations", _) => {
                    return Err(bad(file, format!("`{name}` must be a list")));
                }
                _ => {}
            }
        }
        index.link_parents(file)?;
        Ok(index)
    }

    /// The entity and everything under it, parents before children.
    pub(crate) fn subtree<'a>(&'a self, id: &'a str) -> Vec<&'a str> {
        let mut out = vec![id];
        let mut at = 0;
        while let Some(current) = out.get(at).copied() {
            at += 1;
            for entity in &self.entities {
                if entity.parent.as_deref() == Some(current) {
                    out.push(&entity.id);
                }
            }
        }
        out
    }

    fn link_parents(&mut self, file: &str) -> Result<()> {
        let known: BTreeSet<&str> = self.entities.iter().map(|e| e.id.as_str()).collect();
        let mut parents: BTreeMap<String, String> = BTreeMap::new();
        for relation in self.relations.iter().filter(|r| r.kind == PARENT) {
            if !known.contains(relation.from.as_str()) || !known.contains(relation.to.as_str()) {
                return Err(bad(
                    file,
                    "a parent relation names an entity the scene does not have",
                ));
            }
            if parents
                .insert(relation.from.clone(), relation.to.clone())
                .is_some()
            {
                return Err(bad(file, format!("`{}` has two parents", relation.from)));
            }
        }
        for start in parents.keys() {
            let mut at = start;
            for _ in 0..=parents.len() {
                match parents.get(at) {
                    Some(next) => at = next,
                    None => break,
                }
            }
            if parents.contains_key(at) {
                return Err(bad(file, format!("`{start}` is its own ancestor")));
            }
        }
        for entity in &mut self.entities {
            entity.parent = parents.get(&entity.id).cloned();
        }
        Ok(())
    }
}

fn read_entity(file: &str, at: usize, item: &Value) -> Result<EntityRow> {
    let Value::Struct(fields) = item else {
        return Err(bad(file, format!("entities[{at}] must be a struct")));
    };
    let id = text_of(file, &format!("entities[{at}].id"), item.field("id"))?;
    StableId::parse(id).map_err(|e| bad(file, e))?;
    let name = match item.field("name") {
        None => None,
        some => Some(text_of(file, &format!("entities[{at}].name"), some)?.to_owned()),
    };
    Ok(EntityRow {
        id: id.to_owned(),
        name,
        parent: None,
        fields: fields
            .iter()
            .filter(|(n, _)| n != "id" && n != "name")
            .cloned()
            .collect(),
    })
}

fn read_relation(file: &str, at: usize, item: &Value) -> Result<Relation> {
    let part = |name: &str| {
        text_of(file, &format!("relations[{at}].{name}"), item.field(name)).map(str::to_owned)
    };
    Ok(Relation {
        kind: part("kind")?,
        from: part("from")?,
        to: part("to")?,
    })
}

/// Keeps the newest `keep` entries.
pub(crate) fn trim_removed(removed: &mut Vec<(String, u64)>, keep: usize) {
    if removed.len() > keep {
        removed.drain(..removed.len() - keep);
    }
}

/// An open scene.
#[derive(Debug)]
pub struct SceneDoc {
    path: String,
    text: String,
    /// The hash of `text`, computed once per change of the text (an idle reader asks it every
    /// frame: audit AP-01).
    hash: Hash,
    revision: u64,
    disk: Stamp,
    pub(crate) index: Index,
    changed: BTreeMap<String, u64>,
    removed: Vec<(String, u64)>,
    log: ChangeLog,
    /// The document limits of the project (`format.max_values`, default [`Limits::project`]),
    /// used for every parse of this scene: open, commit and undo probes (L-project-12).
    pub(crate) limits: Limits,
}

impl SceneDoc {
    pub(crate) fn read(root: &Path, path: &str, bytes: &[u8], limits: &Limits) -> Result<Self> {
        let text = std::str::from_utf8(bytes).map_err(|_| bad(path, "it is not valid UTF-8"))?;
        let index = Index::parse(path, text, limits)?;
        let disk = Stamp::of(&root.join(path), bytes);
        Ok(Self {
            path: path.to_owned(),
            text: text.to_owned(),
            hash: disk.hash,
            revision: 0,
            disk,
            index,
            changed: BTreeMap::new(),
            removed: Vec::new(),
            log: ChangeLog::default(),
            limits: *limits,
        })
    }

    /// The path inside the project.
    #[must_use]
    pub fn path(&self) -> &str {
        &self.path
    }

    /// The document text, exactly as it will be saved.
    #[must_use]
    pub fn text(&self) -> &str {
        &self.text
    }

    /// 0 when opened, plus one for every change (an undo is a change).
    #[must_use]
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// Hash of the text; equal to the hash of the file once saved.
    #[must_use]
    pub fn content_hash(&self) -> Hash {
        self.hash
    }

    /// Whether the text differs from the file as the session last read or wrote it.
    #[must_use]
    pub fn is_dirty(&self) -> bool {
        self.content_hash() != self.disk.hash
    }

    /// The entities in file order.
    #[must_use]
    pub fn entities(&self) -> &[EntityRow] {
        &self.index.entities
    }

    /// The entity with this identifier.
    #[must_use]
    pub fn entity(&self, id: &str) -> Option<&EntityRow> {
        self.index.entities.iter().find(|e| e.id == id)
    }

    /// An entity by identifier, else the only one with this exact name.
    #[must_use]
    pub fn resolve(&self, id_or_name: &str) -> Option<&EntityRow> {
        self.entity(id_or_name).or_else(|| {
            let mut named = self
                .index
                .entities
                .iter()
                .filter(|e| e.name.as_deref() == Some(id_or_name));
            let first = named.next()?;
            named.next().is_none().then_some(first)
        })
    }

    /// The revision in which the entity last changed (0: not since the scene was opened).
    #[must_use]
    pub fn changed_in(&self, id: &str) -> u64 {
        self.changed.get(id).copied().unwrap_or(0)
    }

    /// The identifiers removed after revision `since`.
    #[must_use]
    pub fn removed_since(&self, since: u64) -> Vec<&str> {
        self.removed
            .iter()
            .filter(|(_, revision)| *revision > since)
            .map(|(id, _)| id.as_str())
            .collect()
    }

    /// The entity and everything under it, parents before children.
    #[must_use]
    pub fn subtree<'a>(&'a self, id: &'a str) -> Vec<&'a str> {
        self.index.subtree(id)
    }

    /// Checks that the file is still the one this session read or wrote.
    ///
    /// # Errors
    /// `ATL-PROJECT-0009`.
    pub(crate) fn check_disk(&mut self, root: &Path) -> Result<()> {
        let path = root.join(&self.path);
        self.disk.check(&path, &self.path)
    }

    /// Keeps `text` as the new content if it reads as a valid scene; returns the splice that
    /// turns it back and the change record (none when the text is the same).
    ///
    /// # Errors
    /// The reading error; nothing changes.
    pub(crate) fn commit(&mut self, text: String, note: Note) -> Result<(Splice, Option<Change>)> {
        if text == self.text {
            return Ok((Splice::between(&self.text, &text), None));
        }
        let index = Index::parse(&self.path, &text, &self.limits)?;
        let splice = Splice::between(&self.text, &text);
        self.revision += 1;
        let (added, removed) = self.restamp(&index);
        let change = Change {
            revision: self.revision,
            scene: self.path.clone(),
            actor: note.actor,
            command: note.command,
            kind: note.kind,
            ids: note.ids,
            added,
            removed,
        };
        self.log.push(change.clone());
        self.index = index;
        self.hash = Hash::of(text.as_bytes());
        self.text = text;
        Ok((splice, Some(change)))
    }

    /// The change records after revision `since`, oldest first.
    ///
    /// # Errors
    /// `ATL-PROJECT-0017` when the log no longer reaches back to `since`.
    pub fn changes_since(&self, since: u64) -> Result<Vec<&Change>> {
        self.log.since(&self.path, since, self.revision)
    }

    pub(crate) fn set_log_limit(&mut self, keep: usize) {
        self.log.set_keep(keep);
    }

    fn restamp(&mut self, next: &Index) -> (Vec<String>, Vec<String>) {
        let before: BTreeMap<&str, &EntityRow> = self
            .index
            .entities
            .iter()
            .map(|e| (e.id.as_str(), e))
            .collect();
        let now: BTreeSet<&str> = next.entities.iter().map(|e| e.id.as_str()).collect();
        let revision = self.revision;
        for row in &next.entities {
            if before.get(row.id.as_str()) != Some(&row) {
                self.changed.insert(row.id.clone(), revision);
                self.removed.retain(|(id, _)| *id != row.id);
            }
        }
        let mut removed = Vec::new();
        for gone in self
            .index
            .entities
            .iter()
            .filter(|e| !now.contains(e.id.as_str()))
        {
            self.changed.remove(&gone.id);
            self.removed.push((gone.id.clone(), revision));
            removed.push(gone.id.clone());
        }
        let added = next
            .entities
            .iter()
            .filter(|e| !before.contains_key(e.id.as_str()))
            .map(|e| e.id.clone())
            .collect();
        trim_removed(&mut self.removed, REMOVED_KEPT);
        (added, removed)
    }

    /// Records that the text was written to `root`.
    pub(crate) fn mark_written(&mut self, root: &Path) {
        self.disk = Stamp::of(&root.join(&self.path), self.text.as_bytes());
    }

    /// Takes `bytes`, just read from `file`, as the file this scene was read from; the text
    /// stays (`Session::rebase_scene`).
    pub(crate) fn rebase(&mut self, file: &Path, bytes: &[u8]) {
        self.disk = Stamp::of(file, bytes);
    }
}
