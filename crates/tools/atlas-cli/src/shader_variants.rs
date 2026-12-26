//! The variants of the material types of a project (SH-5), for `atlas shader check`: every
//! choice of options its materials make is composed and validated, what they cost is said, an
//! option that changes nothing is named, and the shaders are held to the ones the project
//! accepted (`shaders/variants.txt`, written by `--accept`; without it nothing is compared).

use std::collections::BTreeSet;
use std::path::Path;

use atlas_assets::{MaterialDocument, Project, ProjectPath};
use atlas_core::fs::write_atomically;
use atlas_core::{AtlasError, Result};
use atlas_render::{ShaderRules, Surface};
use atlas_shader::{MaterialType, OptionMode, VariantList, VARIANTS_FILE};

/// What the types of a project gave.
#[derive(Default)]
pub(crate) struct Checked {
    /// The report.
    pub(crate) lines: Vec<String>,
    /// The errors, each with the file that was checked.
    pub(crate) errors: Vec<(String, AtlasError)>,
    list: VariantList,
}

impl Checked {
    /// Composes and validates `ty` and each variant of it that `materials` (each with its file)
    /// need.
    pub(crate) fn add(
        &mut self,
        ty: MaterialType,
        materials: &[(String, MaterialDocument)],
        modules: &[(String, String, String)],
        rules: &ShaderRules,
    ) {
        let file = ty.file().to_owned();
        let surface = match Surface::compile_with(ty, modules, rules) {
            Ok(surface) => surface,
            Err(error) => return self.errors.push((file, error)),
        };
        let ty = surface.material_type();
        let mut used = BTreeSet::new();
        let of_type = materials.iter().filter(|(_, m)| m.type_name() == file);
        for (path, material) in of_type {
            match material.resolve(ty) {
                Ok(values) => _ = used.insert(values.options),
                Err(error) => self.errors.push((path.clone(), error)),
            }
        }
        for options in &used {
            match surface.shader_hash(*options) {
                Ok(hash) => self.list.add(&file, &ty.describe_options(*options), hash),
                Err(error) => self.errors.push((file.clone(), error)),
            }
        }
        if ty.options().is_empty() {
            return;
        }
        match report(ty, &used, rules) {
            Ok(lines) => self.lines.extend(lines),
            Err(error) => self.errors.push((file.clone(), error)),
        }
        for id in surface.unread_options() {
            let line = format!("note: {file}: the option {id} changes nothing in its shader");
            self.lines.push(line);
        }
    }

    /// Holds the shaders to the accepted ones of the project in `dir`, or accepts them, which a
    /// project with an error cannot.
    pub(crate) fn hold(&mut self, dir: &Path, accept: bool) {
        if let Err(error) = self.compare(dir, accept) {
            self.errors.push((VARIANTS_FILE.to_owned(), error));
        }
    }

    fn compare(&mut self, dir: &Path, accept: bool) -> Result<()> {
        let project = Project::open(dir)?;
        let path = ProjectPath::new(VARIANTS_FILE)?;
        let accepted = if project.exists(&path) {
            Some(VariantList::read(VARIANTS_FILE, &project.read(&path)?)?)
        } else {
            None
        };
        if !accept {
            let changes = accepted.map(|accepted| self.list.changes(&accepted));
            return changes.map_or(Ok(()), |c| c.error(VARIANTS_FILE).map_or(Ok(()), Err));
        }
        if !self.errors.is_empty() || (accepted.is_none() && self.list.is_empty()) {
            return Ok(());
        }
        write_atomically(&dir.join(VARIANTS_FILE), self.list.text().as_bytes())?;
        let count = self.list.len();
        self.lines
            .push(format!("{VARIANTS_FILE}: {count} variants accepted"));
        Ok(())
    }
}

/// What the variants of `ty` for the choices `used` cost.
fn report(ty: &MaterialType, used: &BTreeSet<u32>, rules: &ShaderRules) -> Result<Vec<String>> {
    let plan = ty.plan_variants(used, Surface::PIPELINES, rules.budget)?;
    let mut lines = vec![format!(
        "{}: {} variants, {} shaders, {} pipelines",
        ty.file(),
        plan.variants.len(),
        plan.modules.len(),
        plan.pipelines(),
    )];
    for (index, option) in ty.options().iter().enumerate() {
        let demoted = plan.demoted.iter().find(|d| d.option == index);
        if let Some(demoted) = demoted {
            // The run cannot know every material beforehand, so it is the author who demotes.
            lines.push(format!(
                "  {}: over the budget as `{}`; a run draws the variants past it with every option as a branch, and `mode: \"{}\"` here fits",
                option.id,
                demoted.from.name(),
                demoted.to.name(),
            ));
        } else if plan.modes.get(index) != Some(&OptionMode::Dynamic) {
            let times = plan.share_of(ty, index);
            lines.push(format!(
                "  {}: `{}`, {times:.1} times the variants",
                option.id,
                option.mode.name(),
            ));
        }
    }
    Ok(lines)
}
