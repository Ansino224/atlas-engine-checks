//! The window of the setup and of the uninstaller as an app with no window of its own: one
//! screen at a time, and the work on a thread of its own, which reports how far it is.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, TryRecvError};
use std::sync::PoisonError;

use atlas_core::Result;
use atlas_install::{association_owner, folders_to_adopt, start_copy, Progress, HUB_EXE};
use atlas_platform::{DialogKind, DialogRequest, Dialogs};
use atlas_ui::widgets::{Output, Widget, WidgetEvent, Widgets};
use atlas_ui::{Action, Decl, WidgetKey};
use atlas_ui_host::{Ui, UiApp, View};

use super::{install_folder, view, Ended, SharedRegistry, Task};
use crate::demo::node_at;
use crate::session::ThemeChoice;
use crate::strings::{Lang, Strings};
use crate::viewport::render::coded_message;
use crate::wake::Wake;

/// What the window shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Screen {
    /// What will be done, before it starts.
    Ready,
    /// Folders already there that the install would use: the person agrees first.
    Adopt(Vec<String>),
    /// The work, as far as it is.
    Working(Progress),
    /// Done.
    Done,
    /// Not done, and why.
    Failed(String),
}

/// What the work tells the window.
enum Message {
    /// How far it is.
    Progress(Progress),
    /// It stopped before it wrote anything: the person agrees to these folders first.
    Adopt(Vec<String>),
    /// It ended.
    Ended(Result<Ended>),
}

/// Opens the installed Hub, given its path.
pub type Opener = Box<dyn FnMut(&Path) -> Result<()>>;

/// Starts the Hub in its own folder, without waiting for it.
fn open_hub(hub: &Path) -> Result<()> {
    start_copy(hub, &[], hub.parent().unwrap_or(hub))
}

/// The setup window or the uninstall window.
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent facts of the window, each read on its own"
)]
pub struct SetupApp {
    /// What it does; none when there is nothing to install or uninstall.
    task: Option<Task>,
    uninstall: bool,
    registry: SharedRegistry,
    lang: Lang,
    theme: ThemeChoice,
    strings: Option<Strings>,
    screen: Screen,
    /// What an uninstall left because Atlas did not install it.
    left: Vec<String>,
    /// The person agreed to the folders already there.
    adopt: bool,
    /// Another program opens the `.atl` files: a box, clear, offers them to Atlas.
    owned: bool,
    work: Option<Receiver<Message>>,
    opener: Opener,
    dialogs: Option<Dialogs>,
    wake: Wake,
    widgets: Widgets,
    built: Option<Widget>,
    /// The screen changed: the focus goes to its main button.
    refocus: bool,
    /// A picture: no button does anything.
    still: bool,
}

impl SetupApp {
    /// The window of `task`, or of why there is none.
    #[must_use]
    pub fn new(
        task: Result<Task>,
        registry: SharedRegistry,
        lang: Lang,
        theme: ThemeChoice,
    ) -> Self {
        let (task, screen) = match task {
            Ok(task) => (Some(task), Screen::Ready),
            Err(error) => (None, Screen::Failed(coded_message(&error))),
        };
        let owned = matches!(&task, Some(Task::Install { request, .. }) if {
            let registry = registry.lock().unwrap_or_else(PoisonError::into_inner);
            association_owner(&*registry, &request.places.classes_key).is_some()
        });
        Self {
            owned,
            uninstall: matches!(task, Some(Task::Uninstall { .. })),
            task,
            registry,
            lang,
            theme,
            strings: Strings::new().ok(),
            screen,
            left: Vec::new(),
            adopt: false,
            work: None,
            opener: Box::new(open_hub),
            dialogs: None,
            wake: Wake::default(),
            widgets: Widgets::new(),
            built: None,
            refocus: true,
            still: false,
        }
    }

    /// Says it is the uninstall window also when there is nothing to uninstall.
    pub fn set_uninstall(&mut self) {
        self.uninstall = true;
    }

    /// What opens the Hub when the person asks.
    pub fn set_opener(&mut self, opener: Opener) {
        self.opener = opener;
    }

    /// The system's dialogs, for the install folder.
    pub fn set_dialogs(&mut self, dialogs: Dialogs) {
        self.dialogs = Some(dialogs);
    }

    /// What asks for a frame when the work ended or a dialog answered.
    pub fn set_wake(&mut self, wake: &Wake) {
        self.wake = wake.clone();
    }

    /// Only looks: no button does anything from now on (a picture of the window).
    pub fn hold_still(&mut self) {
        self.still = true;
    }

    /// What it shows.
    #[must_use]
    pub fn screen(&self) -> &Screen {
        &self.screen
    }

    /// Shows `screen`.
    pub fn show(&mut self, screen: Screen) {
        self.screen = screen;
        self.refocus = true;
    }

    /// What it does.
    #[must_use]
    pub fn task(&self) -> Option<&Task> {
        self.task.as_ref()
    }

    /// Whether it is the uninstall window.
    #[must_use]
    pub fn is_uninstall(&self) -> bool {
        self.uninstall
    }

    /// Whether the `.atl` files go to Atlas, when another program opens them and the person is
    /// asked.
    #[must_use]
    pub fn associate(&self) -> Option<bool> {
        match &self.task {
            Some(Task::Install { request, .. }) if self.owned => Some(request.take_association),
            _ => None,
        }
    }

    /// The language.
    #[must_use]
    pub fn lang(&self) -> Lang {
        self.lang
    }

    /// What an uninstall left because Atlas did not install it.
    #[must_use]
    pub fn left(&self) -> &[String] {
        &self.left
    }

    /// Whether the work runs: the window does not close before it ended.
    #[must_use]
    pub fn working(&self) -> bool {
        self.work.is_some()
    }

    /// The exit code of the program: 1 when the last try failed.
    #[must_use]
    pub fn exit_code(&self) -> u8 {
        u8::from(matches!(self.screen, Screen::Failed(_)))
    }

    /// The text of `key` in the window's language.
    #[must_use]
    pub fn text(&self, key: &str, args: &[(&str, &str)]) -> String {
        self.strings
            .as_ref()
            .map_or_else(|| key.to_owned(), |s| s.get(self.lang, key, args))
    }

    /// The title of the window.
    #[must_use]
    pub fn title(&self) -> String {
        let key = if self.uninstall {
            "uninstall.title"
        } else {
            "setup.title"
        };
        self.text(key, &[])
    }

    /// The person chose `folder` to install in ([`install_folder`] of it is used).
    pub fn choose(&mut self, folder: &Path) {
        if let Some(Task::Install { request, .. }) = &mut self.task {
            request.places.root = install_folder(folder);
            self.adopt = false;
        }
    }

    /// Starts the work on a thread of its own.
    fn start(&mut self) {
        if self.work.is_some() {
            return;
        }
        let Some(task) = self.task.clone().filter(Task::ready) else {
            return;
        };
        let (registry, adopt, wake) = (self.registry.clone(), self.adopt, self.wake.clone());
        let (send, receive) = std::sync::mpsc::channel();
        let work = move || {
            let message = match folders_asked(&task, adopt) {
                Ok(folders) if !folders.is_empty() => Message::Adopt(folders),
                Err(error) => Message::Ended(Err(error)),
                Ok(_) => Message::Ended(task.run(&registry, adopt, &mut |progress| {
                    let _ = send.send(Message::Progress(progress));
                })),
            };
            let _ = send.send(message);
            wake.wake();
        };
        let thread = std::thread::Builder::new().name("atlas-setup".to_owned());
        match thread.spawn(work) {
            Ok(_) => {
                self.work = Some(receive);
                self.show(Screen::Working(Progress::default()));
            }
            Err(error) => self.show(Screen::Failed(error.to_string())),
        }
    }

    /// Takes what the work said since the last frame.
    fn hear(&mut self) {
        while let Some(work) = &self.work {
            let screen = match work.try_recv() {
                Ok(Message::Progress(progress)) => {
                    self.screen = Screen::Working(progress);
                    continue;
                }
                Err(TryRecvError::Empty) => return,
                Ok(Message::Adopt(folders)) => Screen::Adopt(folders),
                Ok(Message::Ended(ended)) => self.screen_of(ended),
                Err(TryRecvError::Disconnected) => Screen::Failed(self.text("setup.stopped", &[])),
            };
            self.work = None;
            self.show(screen);
        }
    }

    /// The screen of work that ended.
    fn screen_of(&mut self, ended: Result<Ended>) -> Screen {
        match ended {
            Ok(Ended::Uninstalled(done)) if !done.finished() => {
                Screen::Failed(view::locked(&done.locked))
            }
            Ok(Ended::Uninstalled(done)) => {
                self.left = done.plan.left;
                Screen::Done
            }
            Ok(Ended::Installed(_)) => Screen::Done,
            Err(error) => Screen::Failed(coded_message(&error)),
        }
    }

    /// Takes the answer of the folder dialog; a cancel changes nothing.
    fn take_folder(&mut self) {
        match self.dialogs.as_mut().and_then(Dialogs::poll) {
            Some(Ok(folders)) => {
                if let Some(folder) = folders.first() {
                    self.choose(folder);
                }
            }
            Some(Err(error)) => self.show(Screen::Failed(coded_message(&error))),
            None => {}
        }
    }

    /// Asks the system for the install folder.
    fn ask_folder(&mut self) {
        let title = self.text("setup.folder", &[]);
        let Some(Task::Install { request, .. }) = &self.task else {
            return;
        };
        let start = request.places.root.parent().map(Path::to_path_buf);
        let wake = self.wake.clone();
        let Some(dialogs) = self.dialogs.as_mut().filter(|d| !d.is_open()) else {
            return;
        };
        let request = DialogRequest {
            kind: DialogKind::Folder,
            title,
            start,
            filters: Vec::new(),
        };
        if let Err(error) = dialogs.open(&request, move || wake.wake()) {
            self.show(Screen::Failed(coded_message(&error)));
        }
    }

    /// The Hub this setup installed.
    fn hub(&self) -> Option<PathBuf> {
        match &self.task {
            Some(Task::Install { request, .. }) => {
                let parts = HUB_EXE.split('/');
                Some(parts.fold(request.places.root.clone(), |path, part| path.join(part)))
            }
            _ => None,
        }
    }

    /// A button was pressed.
    fn press(&mut self, ui: &mut Ui<'_>, id: &str) {
        if self.still {
            return;
        }
        match id {
            view::LANG => self.lang = self.lang.other(),
            view::CHANGE => self.ask_folder(),
            view::BACK => self.show(Screen::Ready),
            view::CLOSE => ui.request_exit(),
            view::GO => {
                self.adopt |= matches!(self.screen, Screen::Adopt(_));
                self.start();
            }
            view::OPEN => match self.hub().map(|hub| (self.opener)(&hub)) {
                Some(Err(error)) => self.show(Screen::Failed(coded_message(&error))),
                _ => ui.request_exit(),
            },
            _ => {}
        }
    }

    /// A box was ticked or cleared.
    fn tick(&mut self, ui: &Ui<'_>, node: WidgetKey, checked: bool) {
        let rows = match &mut self.task {
            Some(Task::Uninstall { rows, .. }) => rows,
            // The one box of the setup window.
            Some(Task::Install { request, .. }) => {
                request.take_association = checked;
                return;
            }
            None => return,
        };
        for (i, row) in rows.iter_mut().enumerate() {
            let name = view::row_name(i);
            let path = [view::ROOT, view::BODY, view::ROWS, &name, view::BOX];
            if node_at(ui.tree, &path).and_then(|n| ui.tree.key(n)) == Some(node) {
                row.remove = checked;
            }
        }
    }
}

/// The folders an install would adopt that the person did not agree to yet.
fn folders_asked(task: &Task, adopt: bool) -> Result<Vec<String>> {
    match task {
        Task::Install { request, .. } if !adopt => folders_to_adopt(&request.places),
        _ => Ok(Vec::new()),
    }
}

impl UiApp for SetupApp {
    fn declare(&mut self, _: &View<'_>) -> Decl {
        self.hear();
        self.take_folder();
        let widget = view::window(self, &self.theme.theme());
        let decl = widget.decl.clone();
        self.built = Some(widget);
        decl
    }

    fn configure(&mut self, ui: &mut Ui<'_>) {
        if let (Some(root), Some(widget)) = (ui.tree.root(), self.built.take()) {
            // Only a layout style out of range is refused, and this view has none.
            let _ = self.widgets.bind(ui.tree, ui.router, root, &widget, None);
        }
        if std::mem::take(&mut self.refocus) {
            let main = [view::OPEN, view::GO, view::CLOSE]
                .iter()
                .find_map(|name| node_at(ui.tree, &[view::ROOT, view::ACTIONS, name]))
                .and_then(|node| ui.tree.key(node));
            if let Some(key) = main {
                let _ = ui.router.focus(ui.tree, key, ui.out);
            }
        }
    }

    fn on_action(&mut self, ui: &mut Ui<'_>, action: &Action) {
        let mut out = Output::default();
        let actions = std::slice::from_ref(action);
        self.widgets
            .handle(ui.tree, ui.router, actions, 0, &mut out);
        ui.out.extend(out.actions);
        for event in out.events {
            if let WidgetEvent::Toggled { node, checked } = event {
                self.tick(ui, node, checked);
            }
        }
        if let Action::Command(id) = action {
            self.press(ui, id);
        }
    }
}
