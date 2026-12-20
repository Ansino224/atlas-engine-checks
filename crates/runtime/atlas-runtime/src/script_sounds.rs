//! The sound calls of the `.as` and Lua scripts of a run (features `audio` and `scripts` or
//! `lua`), over its [`SoundCommands`] and [`SoundBook`].

use atlas_audio::{Bus, SoundBook, SoundCommand, SoundCommands, SoundHandle, SoundPlay};
use atlas_core::Diagnostics;
use atlas_math::{Real, Vec3};

/// The sounds of a run as a script sees them (`atlas_script_as::Sounds`): handles reserved in
/// the [`SoundCommands`] of the run, the requests of a call that ended well added as commands;
/// an unknown bus name is a diagnostic of the script's system.
pub(crate) struct ScriptSounds<'a> {
    commands: std::cell::RefCell<&'a mut SoundCommands>,
    book: Option<&'a SoundBook>,
    diagnostics: &'a Diagnostics,
    system: &'a str,
}

impl<'a> ScriptSounds<'a> {
    /// The sounds of `commands`, as `book` decided the plays so far, for the system called
    /// `system`.
    pub(crate) fn new(
        commands: &'a mut SoundCommands,
        book: Option<&'a SoundBook>,
        diagnostics: &'a Diagnostics,
        system: &'a str,
    ) -> Self {
        Self {
            commands: std::cell::RefCell::new(commands),
            book,
            diagnostics,
            system,
        }
    }
}

impl atlas_script_as::Sounds for ScriptSounds<'_> {
    fn reserve(&self) -> u64 {
        self.commands.borrow_mut().reserve().0
    }

    fn playing(&self, handle: u64) -> bool {
        let commands = self.commands.borrow();
        self.book
            .is_some_and(|b| b.is_playing(&commands, SoundHandle(handle)))
    }

    fn clip(&self, handle: u64) -> Option<u32> {
        self.book.and_then(|b| b.clip(SoundHandle(handle)))
    }

    fn send(&self, calls: Vec<atlas_script_as::SoundCall>) {
        use atlas_script_as::SoundCall as Call;
        let point = |[x, y, z]: [f64; 3]| Vec3::new(x as Real, y as Real, z as Real);
        let mut commands = self.commands.borrow_mut();
        for call in calls {
            commands.push(match call {
                Call::Play {
                    handle,
                    sound,
                    position,
                } => {
                    let mut play = SoundPlay::new(sound);
                    play.position = position.map(point);
                    SoundCommand::Play(SoundHandle(handle), play)
                }
                Call::Stop(h) => SoundCommand::Stop(SoundHandle(h)),
                Call::Volume(h, v) => SoundCommand::Volume(SoundHandle(h), v as f32),
                Call::Pitch(h, p) => SoundCommand::Pitch(SoundHandle(h), p as f32),
                Call::Position(h, at) => SoundCommand::Position(SoundHandle(h), point(at)),
                Call::Bus(h, name) => match Bus::from_name(&name) {
                    Ok(bus) => SoundCommand::Bus(SoundHandle(h), bus),
                    Err(error) => {
                        let diagnostic = error
                            .to_diagnostic()
                            .with_context("system", self.system.to_owned())
                            .with_subject(format!("system:{}", self.system));
                        self.diagnostics.report(diagnostic);
                        continue;
                    }
                },
            });
        }
    }
}
