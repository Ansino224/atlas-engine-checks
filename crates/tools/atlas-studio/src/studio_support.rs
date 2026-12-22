//! Test support for the Studio scenarios: a project folder per test, a Studio session over the
//! test font, and helpers that click, type and read the surface.

use std::path::{Path, PathBuf};
use std::time::Duration;

use atlas_platform::{ButtonState, Key as PKey, MouseButton, PlatformEvent};
use atlas_project::ComponentTypes;
use atlas_ui::{LocalKey, NodeKind, UiNode, UiTree};
use atlas_ui_host::FrameReport;

use crate::chrome::{BODY, DOCK};
use crate::panel::CONTENT;
use crate::session::{Session, SessionOptions, ThemeChoice};
use crate::shell::Studio;
use crate::strings::Lang;

#[derive(Default)]
pub struct Health {
    hp: i32,
    regen: f32,
}
atlas_reflect::reflect!(Health {
    hp: i32,
    regen: f32
});

#[derive(Default)]
pub struct Tag {
    label: String,
}
atlas_reflect::reflect!(Tag { label: String });

pub fn components() -> ComponentTypes {
    let mut t = ComponentTypes::default();
    t.register::<Health>().register::<Tag>();
    t
}

/// The scene of the fixture: a root with two children, a loose entity, fields of every kind.
pub const SCENE: &str = "//! atlas scene 1
{
  entities: [
    { id: \"ent_world\", name: \"World\" },
    { id: \"ent_alpha\", name: \"Alpha\", Health: { hp: 5, regen: 0.5 } },
    { id: \"ent_bravo\", name: \"Beta\", label: \"x\", pos: [1.0, 2.0, 3.0], on: true },
    { id: \"ent_gamma\", name: \"Gamma\" },
  ],
  relations: [
    { kind: \"parent\", from: \"ent_alpha\", to: \"ent_world\" },
    { kind: \"parent\", from: \"ent_bravo\", to: \"ent_world\" },
  ],
}
";

/// A project folder deleted on drop.
pub struct Folder(PathBuf);

impl Folder {
    /// A project named after the test with `scene` as its entry scene.
    pub fn project(test: &str, scene: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("atlas-studio-{test}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        atlas_project::create_project(&dir).unwrap();
        // As a project from before the sections: it does not place by kind (a test that wants it
        // writes the file).
        std::fs::remove_file(dir.join(atlas_project::STUDIO_CONFIG_FILE)).unwrap();
        std::fs::write(dir.join("scenes/main.atl"), scene).unwrap();
        // A fixed name: the folder name holds the process id, and the status bar shows the name.
        let manifest = atlas_project::Manifest::new("fixture")
            .unwrap()
            .to_text()
            .unwrap();
        std::fs::write(dir.join(atlas_project::MANIFEST_FILE), manifest).unwrap();
        Self(dir)
    }

    pub fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

pub fn options(size: (u32, u32), lang: Lang, theme: ThemeChoice) -> SessionOptions {
    SessionOptions {
        size,
        scale: 1.0,
        lang,
        theme,
    }
}

pub const FRAME: Duration = Duration::from_millis(16);

/// A Studio session with the fixture open.
pub struct Rig {
    pub s: Session<Studio>,
    pub dir: Folder,
}

impl Rig {
    pub fn new(test: &str) -> Self {
        Self::with(test, SCENE, (1280, 720), Lang::En, ThemeChoice::Dark)
    }

    pub fn with(test: &str, scene: &str, size: (u32, u32), lang: Lang, theme: ThemeChoice) -> Self {
        let dir = Folder::project(test, scene);
        let mut s = Session::studio(crate::tests::bridge(), &options(size, lang, theme));
        s.app_mut().set_components(components());
        s.app_mut().open(dir.path()).unwrap();
        let mut rig = Self { s, dir };
        rig.settle();
        rig
    }

    pub fn studio(&self) -> &Studio {
        self.s.app()
    }

    pub fn settle(&mut self) {
        for _ in 0..3 {
            self.s.frame(&[], FRAME);
        }
        assert!(
            self.studio().fault().is_none(),
            "{:?}",
            self.studio().fault()
        );
    }

    pub fn tree(&self) -> &UiTree {
        self.s.host().tree()
    }

    /// The slot node of a panel (its header and its content).
    pub fn slot(&self, id: &str) -> Option<UiNode> {
        let tree = self.tree();
        let dock = self.s.node(&["studio", BODY, DOCK])?;
        let mut stack = vec![dock];
        while let Some(n) = stack.pop() {
            if tree.local_key(n) == Some(LocalKey::named(id))
                && tree.kind(n) == Some(NodeKind::Panel)
            {
                return Some(n);
            }
            stack.extend(tree.children(n));
        }
        None
    }

    /// The content node of a panel.
    pub fn panel(&self, id: &str) -> Option<UiNode> {
        let tree = self.tree();
        let slot = self.slot(id)?;
        tree.children(slot)
            .find(|c| tree.local_key(*c) == Some(LocalKey::named(CONTENT)))
    }

    /// The node `name` anywhere in the toolbar row under the title bar (a tool, Global or Local,
    /// a snap step).
    pub fn toolbar_node(&self, name: &str) -> Option<UiNode> {
        let tree = self.tree();
        let mut stack = vec![self.s.node(&["studio", crate::chrome::TOOLBAR])?];
        while let Some(n) = stack.pop() {
            if tree.local_key(n) == Some(LocalKey::named(name)) {
                return Some(n);
            }
            stack.extend(tree.children(n));
        }
        None
    }

    pub fn under(&self, from: UiNode, path: &[&str]) -> Option<UiNode> {
        let p: Vec<String> = path.iter().map(|s| (*s).to_owned()).collect();
        crate::panel::path_from(self.tree(), from, &p)
    }

    /// The rectangle of the mark `name` drawn over the view: an icon, a name label, a box.
    pub fn mark(&self, name: &str) -> Option<atlas_ui::layout::Rect> {
        self.studio().mark(name).map(|m| m.rect)
    }

    /// The centre of `node` where it is drawn (a row of a scrolled list where the list shows it).
    pub fn centre(&self, node: UiNode) -> (f32, f32) {
        let r = self.tree().scrolled_rect(node).unwrap();
        (r.x + r.w / 2.0, r.y + r.h / 2.0)
    }

    pub fn row(&self, id: &str) -> UiNode {
        let h = self.panel(crate::panels::hierarchy::ID).expect("hierarchy");
        self.under(h, &["list", id])
            .unwrap_or_else(|| panic!("no row {id}"))
    }

    /// The names shown by the hierarchy, top to bottom.
    pub fn names(&self) -> Vec<String> {
        let tree = self.tree();
        let Some(h) = self.panel(crate::panels::hierarchy::ID) else {
            return Vec::new();
        };
        let list = self.under(h, &["list"]).unwrap();
        tree.children(list)
            .filter_map(|row| {
                tree.children(row)
                    .find(|c| tree.local_key(*c) == Some(LocalKey::named("name")))
                    .and_then(|n| crate::look::shown_text(tree, n))
            })
            .collect()
    }

    pub fn events(&mut self, events: &[PlatformEvent]) {
        self.s.frame(events, FRAME);
        self.s.frame(&[], FRAME);
    }

    pub fn click_node(&mut self, node: UiNode, held: &[PKey]) {
        let (x, y) = self.centre(node);
        let mut ev = vec![PlatformEvent::MouseMove {
            x: f64::from(x),
            y: f64::from(y),
        }];
        ev.extend(held.iter().map(|k| key(*k, true)));
        ev.push(PlatformEvent::MouseButton {
            button: MouseButton::Left,
            state: ButtonState::Pressed,
        });
        ev.push(PlatformEvent::MouseButton {
            button: MouseButton::Left,
            state: ButtonState::Released,
        });
        ev.extend(held.iter().map(|k| key(*k, false)));
        self.events(&ev);
    }

    pub fn click_row(&mut self, id: &str, held: &[PKey]) {
        let node = self.row(id);
        let name = self.under(node, &["name"]).unwrap_or(node);
        self.click_node(name, held);
    }

    /// A key, with modifiers held around it.
    pub fn key(&mut self, k: PKey, held: &[PKey]) {
        let mut ev: Vec<PlatformEvent> = held.iter().map(|m| key(*m, true)).collect();
        ev.push(key(k, true));
        ev.push(key(k, false));
        ev.extend(held.iter().map(|m| key(*m, false)));
        self.events(&ev);
    }

    pub fn type_text(&mut self, t: &str) {
        self.events(&[PlatformEvent::Text(t.to_owned())]);
    }

    pub fn selected(&self) -> Vec<String> {
        self.studio().shared().selection.ids().to_vec()
    }

    pub fn entity_name(&self, id: &str) -> Option<String> {
        let p = self.studio().shared().project.as_ref()?;
        p.scene()?.entity(id)?.name.clone()
    }

    pub fn entity_count(&self) -> usize {
        let p = self.studio().shared().project.as_ref().unwrap();
        p.scene().unwrap().entities().len()
    }

    /// The inspector rows of the selected entity, every component open.
    pub fn inspector_rows(&self) -> Vec<crate::panels::inspector::Row> {
        let p = self.studio().shared().project.as_ref().unwrap();
        let id = self.studio().shared().selection.primary().unwrap();
        let e = p.scene().unwrap().entity(id).unwrap();
        crate::panels::inspector::rows(
            e,
            p.components(),
            &std::collections::BTreeSet::new(),
            crate::panels::inspector::Mode::Complete,
        )
    }

    pub fn scene_text(&self) -> String {
        let p = self.studio().shared().project.as_ref().unwrap();
        p.scene().unwrap().text().to_owned()
    }
}

/// The parts a frame declared on their own: the panel and its part, or `shell` and `status`; the
/// frame did not declare the whole interface.
pub fn declared_parts(r: &Rig, report: &FrameReport) -> Vec<(&'static str, &'static str)> {
    assert!(
        report.declared == 0 || !report.parts.is_empty(),
        "the whole interface was declared: {} nodes",
        report.declared
    );
    let name = |key| r.studio().panels().part_of(key);
    report
        .parts
        .iter()
        .map(|(key, _)| name(*key).unwrap_or(("shell", "status")))
        .collect()
}

pub fn key(k: PKey, pressed: bool) -> PlatformEvent {
    PlatformEvent::Key {
        key: k,
        state: if pressed {
            ButtonState::Pressed
        } else {
            ButtonState::Released
        },
        repeat: false,
    }
}

pub const CTRL: PKey = PKey::Control;
pub const SHIFT: PKey = PKey::Shift;
