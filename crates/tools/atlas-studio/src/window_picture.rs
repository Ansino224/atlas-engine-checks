//! The project picture the window makes for the start screen (`hub.md` section 11.2).

use super::StudioWindow;

/// A project picture on its way (`hub.md` section 11.2): drawn on the GPU on frame `frame`, read
/// back on a later frame, when the pass has finished, so the read does not wait for it.
pub(super) struct Shot {
    pub(super) root: std::path::PathBuf,
    pub(super) texture: atlas_rhi::Texture,
    pub(super) frame: u64,
}

impl StudioWindow {
    /// The project picture, one step a frame so no frame carries two: a picture the Studio
    /// asks for (`drawn`: the viewport drew this frame) is queued; on the next frame it is drawn
    /// clean at 1920 by 1080; on the one after it is read back, when the GPU pass has ended, and
    /// given to the Studio's writer (encoded and written on its thread). A failure is a console
    /// line, never a stop.
    pub(super) fn picture(&mut self, drawn: bool) {
        let Some(gfx) = self.gfx.as_mut() else {
            return;
        };
        let problem = if let Some(shot) = self.shot.take() {
            if shot.frame == self.frame {
                self.shot = Some(shot);
                return;
            }
            let (width, height) = (shot.texture.width(), shot.texture.height());
            match gfx.gpu.read_texture(&shot.texture) {
                Ok(rgba) => {
                    let picture = crate::start::thumbnail::Picture {
                        width,
                        height,
                        rgba,
                    };
                    self.session.app_mut().write_picture(shot.root, picture);
                    None
                }
                Err(e) => Some(e),
            }
        } else {
            let Some(root) = self.queued.take() else {
                self.queued = self.session.app_mut().take_picture(drawn);
                // A project that closed is drawn now: the next frame forgets it.
                let open = self.session.app().shared().project.is_some();
                if !open && self.queued.is_some() {
                    self.picture(drawn);
                }
                return;
            };
            let view = &self.session.app().shared().view;
            let size = crate::start::thumbnail::PICTURE_SIZE;
            let viewport = gfx.viewport.get(&gfx.gpu);
            match viewport.and_then(|v| v.draw_picture(&gfx.gpu, view, size)) {
                Ok(texture) => {
                    let frame = self.frame;
                    self.shot = Some(Shot {
                        root,
                        texture,
                        frame,
                    });
                    None
                }
                Err(e) => Some(e),
            }
        };
        if let Some(e) = problem {
            let shared = self.session.app_mut().shared_mut();
            shared.report(crate::panel::Diagnostic::of(&e, None));
        }
    }
}
