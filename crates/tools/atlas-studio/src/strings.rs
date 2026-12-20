//! The Studio strings: `en` and `es` catalogues of `atlas-l10n` (ADR 0018), embedded.

use atlas_core::Result;
use atlas_l10n::{Locale, Translator};

/// The interface language.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lang {
    /// English.
    En,
    /// Spanish.
    Es,
}

impl Lang {
    /// The language with this code (`en` or `es`).
    #[must_use]
    pub fn parse(code: &str) -> Option<Self> {
        match code {
            "en" => Some(Self::En),
            "es" => Some(Self::Es),
            _ => None,
        }
    }

    /// The other language.
    #[must_use]
    pub fn other(self) -> Self {
        match self {
            Self::En => Self::Es,
            Self::Es => Self::En,
        }
    }

    fn locale(self) -> Result<Locale> {
        Locale::parse(match self {
            Self::En => "en",
            Self::Es => "es",
        })
    }
}

/// The keys the demo panel and the shell use; every catalogue has all of them.
pub const KEYS: &[&str] = &[
    "title",
    "add",
    "count",
    "row",
    "theme.dark",
    "theme.light",
    "lang",
    "cmd.studio.palette",
    "cmd.studio.undo",
    "cmd.studio.redo",
    "cmd.studio.open",
    "cmd.studio.save",
    "cmd.studio.quit",
    "cmd.studio.leave.save",
    "cmd.studio.leave.discard",
    "cmd.studio.leave.cancel",
    "leave.title",
    "cmd.studio.theme",
    "cmd.studio.lang",
    "cmd.studio.accent",
    "cmd.studio.zoom.in",
    "cmd.studio.zoom.out",
    "cmd.studio.zoom.reset",
    "cmd.studio.panel.toggle",
    "cmd.studio.panel.toggle.hierarchy",
    "cmd.studio.panel.toggle.files",
    "cmd.studio.panel.toggle.viewport",
    "cmd.studio.panel.toggle.console",
    "cmd.studio.panel.toggle.inspector",
    "cmd.studio.panel.toggle.game",
    "cmd.studio.panel.move",
    "cmd.studio.panel.move.left",
    "cmd.studio.panel.move.right",
    "cmd.studio.panel.move.up",
    "cmd.studio.panel.move.down",
    "cmd.studio.panel.move.tab",
    "cmd.studio.panel.activate",
    "cmd.studio.panel.maximise",
    "cmd.studio.layout.scene",
    "cmd.studio.layout.script",
    "cmd.studio.layout.animation",
    "cmd.studio.layout.reset",
    "cmd.studio.layout.save",
    "cmd.studio.layout.save_project",
    "cmd.studio.layout.apply",
    "cmd.studio.layout.remove",
    "cmd.studio.layout.menu",
    "cmd.console.show.problems",
    "cmd.console.show.errors",
    "cmd.console.show.warnings",
    "cmd.console.show.messages",
    "cmd.console.copy_all",
    "cmd.console.clear",
    "menu.panels",
    "menu.layout",
    "layout.name",
    "panel.tabs",
    "panel.move",
    "panel.move.left",
    "panel.move.right",
    "panel.move.up",
    "panel.move.down",
    "panel.move.tab",
    "cmd.hierarchy.create",
    "cmd.hierarchy.add.cube",
    "cmd.hierarchy.add.sphere",
    "cmd.hierarchy.add.point_light",
    "cmd.hierarchy.add.spot_light",
    "cmd.hierarchy.add.camera",
    "cmd.hierarchy.add.model",
    "hierarchy.models.none",
    "cmd.files.open",
    "cmd.files.rename",
    "cmd.files.new_folder",
    "cmd.files.copy_path",
    "cmd.files.show_in_folder",
    "cmd.hierarchy.drop",
    "cmd.inspector.drop",
    "cmd.viewport.place",
    "inspector.none",
    "cmd.hierarchy.cut",
    "cmd.hierarchy.select_all",
    "cmd.hierarchy.reparent",
    "hierarchy.root",
    "hierarchy.filter",
    "hierarchy.eye",
    "cmd.viewport.tool.move",
    "cmd.viewport.tool.rotate",
    "cmd.viewport.tool.scale",
    "cmd.viewport.space.toggle",
    "cmd.viewport.pivot.toggle",
    "viewport.space.global",
    "viewport.space.local",
    "viewport.pivot.pivot",
    "viewport.pivot.center",
    "cmd.viewport.view.projection",
    "cmd.viewport.view.shading",
    "cmd.viewport.view.grid",
    "cmd.viewport.view.sky",
    "cmd.viewport.view.align",
    "viewport.view.perspective",
    "viewport.view.orthographic",
    "viewport.view.lit",
    "viewport.view.unlit",
    "cmd.viewport.environment.add",
    "cmd.viewport.frame",
    "cmd.project.open",
    "cmd.project.state",
    "cmd.project.save",
    "cmd.scene.open",
    "cmd.scene.close",
    "cmd.scene.find",
    "cmd.scene.get",
    "cmd.scene.changes",
    "cmd.scene.claim",
    "cmd.scene.claims",
    "cmd.scene.release",
    "cmd.scene.redo",
    "cmd.scene.entity.create",
    "cmd.scene.entity.delete",
    "cmd.scene.entity.duplicate",
    "cmd.scene.entity.copy",
    "cmd.scene.entity.paste",
    "cmd.scene.entity.rename",
    "cmd.scene.entity.reparent",
    "cmd.scene.entity.move",
    "cmd.scene.entity.set",
    "cmd.scene.entity.set_many",
    "cmd.scene.component.add",
    "cmd.scene.component.remove",
    "cmd.scene.component.set",
    "cmd.scene.component.get",
    "menu.bar",
    "menu.file",
    "menu.edit",
    "menu.view",
    "panel.hierarchy",
    "panel.inspector",
    "panel.console",
    "panel.viewport",
    "panel.files",
    "panel.more",
    "panel.close",
    "status.revision",
    "status.unsaved",
    "status.saving",
    "status.saved",
    "status.diagnostics",
    "open.path",
    "inspector.add",
    "palette.query",
    "inspector.name",
    "menu.run",
    "cmd.studio.play",
    "cmd.studio.pause",
    "cmd.studio.step",
    "cmd.studio.stop",
    "cmd.studio.play.mode",
    "cmd.studio.play.maximise",
    "cmd.studio.play.pause_on_error",
    "cmd.studio.play.here",
    "cmd.studio.play.restart",
    "cmd.studio.play.scale",
    "panel.game",
    "game.fps",
    "game.ms",
    "game.tick",
    "cmd.studio.version.save",
    "cmd.studio.version.restore",
    "cmd.studio.recover",
    "cmd.studio.recover.discard",
    "panel.versions",
    "status.recovery",
    "versions.restore",
    "versions.confirm",
    "cmd.studio.project.new",
    "cmd.studio.project.create",
    "cmd.studio.recent.open",
    "cmd.studio.recent.pin",
    "cmd.studio.recent.remove",
    "cmd.studio.recent.locate",
    "cmd.studio.start.empty_view",
    "cmd.studio.folder.choose",
    "cmd.studio.show_in_folder",
    "start.new",
    "start.no_scene",
    "start.new_path",
    "start.create",
    "start.pin",
    "start.unpin",
    "start.remove",
    "start.locate",
    "start.choose",
    "start.show",
    "template.data",
    "template.native",
    "status.disk_changed",
    "cmd.studio.disk.reload",
    "cmd.studio.disk.keep",
    "inspector.mode.simple",
    "inspector.mode.complete",
    "inspector.remove",
    "inspector.more",
    "cmd.inspector.reset",
    "cmd.inspector.copy",
    "cmd.inspector.paste",
    "inspector.mixed",
    "inspector.search",
    "inspector.item",
    "inspector.item.add",
    "inspector.item.up",
    "inspector.item.down",
    "inspector.item.remove",
    "inspector.lock",
    "inspector.filter",
    "inspector.step_down",
    "inspector.step_up",
    "inspector.range",
    "inspector.expression.unfinished",
    "inspector.expression.unclosed",
    "inspector.expression.unopened",
    "inspector.expression.character",
    "inspector.expression.zero",
    "inspector.expression.too_big",
    "cmd.inspector.lock",
    "cmd.inspector.show_problem",
    "console.errors",
    "console.warnings",
    "console.messages",
    "console.clear",
    "console.problems",
    "console.no_problems",
    "console.search",
    "console.skipped",
    "cmd.console.search",
    "cmd.studio.problems.show",
    "bar.more",
    "run.target",
    "status.snap",
    "status.entities",
    "status.fps",
    "status.ms",
    "component.transform",
    "field.position",
    "field.rotation",
    "field.scale",
    "workspace.list",
    "workspace.scene",
    "workspace.script",
    "workspace.interface",
    "workspace.animation",
    "workspace.audio",
    "workspace.add",
    "header.layout",
    "run.stopping",
    "run.target.window",
    "run.target.headless",
    "toolbar.select",
    "toolbar.move",
    "toolbar.rotate",
    "toolbar.scale",
    "toolbar.add",
    "toolbar.search",
    "cmd.studio.space.set",
    "cmd.studio.play.target",
    "run.unavailable",
    "palette.none",
    "palette.entity",
    "cmd.studio.entity.show",
]; // fixed: the keys of the demo panel and the shell

/// The catalogue texts, for tests that compare the tables themselves.
#[cfg(test)]
pub(crate) const CATALOGUES: [&str; 2] = [EN, ES];

const EN: &str = include_str!("../locales/en.l10n.atl");
const ES: &str = include_str!("../locales/es.l10n.atl");

/// Both catalogues, ready to translate.
#[derive(Debug)]
pub struct Strings {
    translator: Translator,
}

impl Strings {
    /// Loads the embedded catalogues.
    ///
    /// # Errors
    /// A catalogue of the build is damaged (a bug of this crate).
    pub fn new() -> Result<Self> {
        let mut translator = Translator::new();
        translator.load("en.l10n.atl", EN)?;
        translator.load("es.l10n.atl", ES)?;
        Ok(Self { translator })
    }

    /// Whether the catalogue of a language has a key.
    #[must_use]
    pub fn has(&self, lang: Lang, key: &str) -> bool {
        lang.locale()
            .is_ok_and(|locale| self.translator.translate(&locale, key, &[]).is_ok())
    }

    /// The text of a key with the plural form of a count, the key itself when it cannot be
    /// resolved.
    #[must_use]
    pub fn count(&self, lang: Lang, key: &str, count: u64) -> String {
        let n = i64::try_from(count).unwrap_or(i64::MAX);
        let text = lang
            .locale()
            .and_then(|l| self.translator.translate_plural(&l, key, n, &[]));
        text.unwrap_or_else(|_| key.to_owned())
    }

    /// The text of a key in a language, the key itself when it cannot be resolved.
    #[must_use]
    pub fn get(&self, lang: Lang, key: &str, args: &[(&str, &str)]) -> String {
        match lang.locale() {
            Ok(locale) => self.translator.display(&locale, key, args),
            Err(_) => key.to_owned(),
        }
    }
}
