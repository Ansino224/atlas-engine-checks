//! What the declaration roots of the Studio read of [`Shared`]: every field is given here or named
//! as not shown, so a new one does not compile until somebody says which it is.

use atlas_ui_host::{Input, Model};

use super::Shared;
use crate::panels::files::edit::RecycleBin;
use crate::play::Play;

impl Model for Shared {
    fn inputs(&self, each: &mut dyn FnMut(&dyn Input)) {
        let Self {
            project,
            selection,
            files,
            bin,
            lang,
            diagnostics,
            view,
            play,
            check,
            recovery,
            versions,
            armed_restore,
            clock_s,
            live,
            disk_changed,
            reveal,
            reveal_file,
            console_focus,
            frame,
            scene_stats,
            notice,
            dialogs,
            look,
            opens,
            strings,
            shaders,
            // It declares everything, whatever the cells say.
            changed: _,
            // What it does shows as the versions and the recovery.
            history: _,
            // What it finds shows as the components of the project.
            scripts: _,
            // What a click on a link runs.
            editor: _,
            // Messages to the shell, and the counts that name and join lines.
            wake: _,
            intents: _,
            progress: _,
            lines_taken: _,
            next_id: _,
        } = self;
        view.inputs(each);
        shaders.inputs(each);
        let cells: [&dyn Input; 24] = [
            project,
            selection,
            files,
            bin,
            lang,
            diagnostics,
            play,
            check,
            recovery,
            versions,
            armed_restore,
            clock_s,
            live,
            disk_changed,
            reveal,
            reveal_file,
            console_focus,
            frame,
            scene_stats,
            notice,
            dialogs,
            look,
            opens,
            strings,
        ];
        for cell in cells {
            each(cell);
        }
    }
}

impl Shared {
    /// Sets where a deleted file goes.
    pub fn set_bin(&mut self, bin: Box<dyn RecycleBin>) {
        *self.bin = Some(bin);
    }

    /// The work of every frame on the run: a declaration follows only when what the interface
    /// shows of it changed ([`Play::face`]).
    pub(crate) fn play_op<R>(&mut self, work: impl FnOnce(&mut Play) -> R) -> R {
        let before = self.play.face();
        let result = self.play.change_if(work, |_| false);
        if self.play.face() != before {
            self.play.touch();
        }
        result
    }

    /// The numbers the window gives every frame (the editor's rate, what the last 3D pass drew)
    /// count as changed: what shows them declares them with whatever is declared now.
    pub(crate) fn show_readings(&mut self) {
        self.frame.touch();
        self.scene_stats.touch();
    }
}
