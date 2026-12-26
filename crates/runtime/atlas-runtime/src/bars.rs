//! The picture of a window outside the range of aspects a project supports
//! (`display.aspect_min`, `display.aspect_max`): the scene and its interface are drawn at the
//! size of the part inside the bars and laid in the middle of black, by the window
//! ([`Bars`], on the device) and by the Studio's view and a captured picture ([`padded`], on the
//! pixels read back). [`cameras`] gives the cameras of a picture the fit of `camera.fov_fit`.

use atlas_camera::Picture;

/// The main camera of `s` and those over it as a target of `size` shows them. The cameras of
/// view textures keep their lens: the project chose the shape of their texture.
#[cfg(any(feature = "window", feature = "capture", test))]
pub(crate) fn cameras(
    s: &crate::Snapshot,
    size: (u32, u32),
) -> (atlas_render::Camera, Vec<atlas_render::StackCamera>) {
    use atlas_render::{Camera, StackCamera};
    let aspect = Picture::whole(size).aspect();
    let fitted = |camera: &Camera| Camera {
        fov_y: s.fit.fov_y(camera.fov_y, aspect),
        ortho_height: camera.ortho_height.map(|h| s.fit.ortho_height(h, aspect)),
        ..*camera
    };
    let over = s.stack.cameras.iter().map(|over| StackCamera {
        camera: fitted(&over.camera),
        ..*over
    });
    (fitted(&s.camera), over.collect())
}

/// `pixels` (RGBA8, the size of `picture`) in the middle of a black frame of `size`; as they are
/// when the picture fills it, and a frame skipped (no pixels) stays one.
pub(crate) fn padded(pixels: Vec<u8>, picture: Picture, size: (u32, u32)) -> Vec<u8> {
    if pixels.is_empty() || picture == Picture::whole(size) {
        return pixels;
    }
    let bytes = |side: u32| side as usize * 4;
    let mut out = [0, 0, 0, 255].repeat(size.0 as usize * size.1 as usize);
    let rows = out
        .chunks_exact_mut(bytes(size.0))
        .skip(picture.y as usize)
        .zip(pixels.chunks_exact(bytes(picture.width)));
    for (row, inner) in rows {
        if let Some(middle) = row.get_mut(bytes(picture.x)..bytes(picture.x + picture.width)) {
            middle.copy_from_slice(inner);
        }
    }
    out
}

/// The texture a window with bars draws its picture into, kept from frame to frame.
#[cfg(feature = "window")]
#[derive(Default)]
pub(crate) struct Bars(Option<atlas_rhi::Texture>);

#[cfg(feature = "window")]
impl Bars {
    /// Calls `draw` with the texture the frame is drawn into: `dest` itself when `picture` fills
    /// it, else one of the size of `picture`, then laid in the middle of a black `dest`.
    pub(crate) fn draw(
        &mut self,
        gpu: &atlas_rhi::Gpu,
        renderer: &mut atlas_render::Renderer,
        picture: Picture,
        dest: &atlas_rhi::Texture,
        draw: impl FnOnce(&mut atlas_render::Renderer, &atlas_rhi::Texture) -> atlas_core::Result<()>,
    ) -> atlas_core::Result<()> {
        use atlas_rhi::TextureUsage as Use;
        if picture == Picture::whole((dest.width(), dest.height())) {
            self.0 = None;
            return draw(renderer, dest);
        }
        let (width, height) = picture.size();
        let kept = self
            .0
            .take()
            .filter(|t| (t.width(), t.height()) == (width, height));
        let inner = match kept {
            Some(texture) => texture,
            None => gpu.create_texture(
                "picture between the bars",
                width,
                height,
                dest.format(),
                Use::RENDER_TARGET | Use::SAMPLED,
            )?,
        };
        draw(renderer, &inner)?;
        renderer.lay_in_black(gpu, dest, &inner, (picture.x, picture.y))?;
        self.0 = Some(inner);
        Ok(())
    }
}
