//! The game interface between a run and its picture (feature `game-ui`), one path for the window
//! (`game_ui_window`) and the Studio's view (`view_run`): the source and the presenter of the
//! loop share an exchange. Each frame the source side ([`UiSide`]) hands the frame's pointer
//! events over and gives the run the clicks of the last frame (they join the next tick), then
//! publishes the run's interface state and the focus moves of its ticks; the picture side
//! ([`UiPaint`]) applies the moves, draws that state at the picture's size and leaves the clicks
//! it raised (a focused button's accept among them). When the run goes to another scene
//! (APP-1) the source side hands its interface over and the picture side draws that one, or none.
//! Built with `window` or `capture`, the
//! paths that draw an interface; a capture has the picture side alone.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use atlas_core::{AtlasError, Result};
#[cfg(feature = "window")]
use atlas_platform::InputState;
use atlas_platform::PlatformEvent;
use atlas_render::ViewRect;
#[cfg(feature = "window")]
use atlas_ui_runtime::pointer_events;
use atlas_ui_runtime::{GameUiView, PhysRect, ShownView, UiNav, UiState};

#[cfg(feature = "window")]
use crate::{ProjectSource, View};

use crate::game_ui::UiParts;

/// What the source and the presenter pass each other.
#[derive(Default)]
struct Exchange {
    state: Option<UiState>,
    events: Vec<PlatformEvent>,
    clicks: Vec<String>,
    /// The interface moves of the ticks run since the last frame.
    nav: Vec<UiNav>,
    /// The scene of the run ([`Snapshot::scene`](crate::Snapshot)).
    turn: u32,
    /// Its interface, when the picture side has that of the scene before.
    next: Option<Next>,
}

/// The interface of another scene, or none.
struct Next(Option<UiParts>);

type Shared = Arc<Mutex<Exchange>>;

fn lock(shared: &Shared) -> MutexGuard<'_, Exchange> {
    // The exchange holds plain values: a panic elsewhere cannot leave it half-written.
    shared.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The source side of a run.
#[cfg(feature = "window")]
pub(crate) struct UiSide {
    shared: Shared,
    pointer: Option<(f64, f64)>,
}

#[cfg(feature = "window")]
impl UiSide {
    /// The interface exchange around a frame of `inner` drawn by `frame`, with the frame's
    /// `input`.
    pub(crate) fn around(
        &mut self,
        inner: &mut ProjectSource,
        input: &InputState,
        frame: impl FnOnce(&mut ProjectSource) -> Result<Option<View>>,
    ) -> Result<Option<View>> {
        // While the console has the keys the interface gets no pointer event (CN-6a); a press
        // it never saw cannot click on its release after the console closes.
        let captured = inner.console_has_focus();
        let clicks = {
            let mut x = lock(&self.shared);
            if !captured {
                x.events.extend(pointer_events(input, &mut self.pointer));
            }
            std::mem::take(&mut x.clicks)
        };
        inner.run_mut().ui_press(&clicks);
        let view = frame(inner)?;
        let nav = inner.run_mut().ui_take_nav();
        let run = inner.run();
        let turn = run.meshes.turn();
        let mut x = lock(&self.shared);
        if x.turn != turn {
            // The events and the clicks were for the screens of the scene before.
            *x = Exchange {
                turn,
                next: Some(Next(run.ui_parts())),
                ..Exchange::default()
            };
        }
        x.state = run.ui_state();
        x.nav.extend(nav);
        Ok(view)
    }
}

/// The picture side of a run whose interface a [`GameUiView`] draws.
pub(crate) struct UiPaint {
    /// `None`: the scene has no interface.
    view: Option<GameUiView>,
    shared: Shared,
}

impl UiPaint {
    /// Applies the moves, draws the published state at `size` into the surface of
    /// [`UiPaint::view`] and keeps the clicks it raised for the source; the rectangles repainted,
    /// `None` for a scene without an interface.
    ///
    /// # Errors
    /// The interface could not be built, or its font does not load.
    pub(crate) fn paint(&mut self, size: (u32, u32)) -> Result<Option<Vec<PhysRect>>> {
        let (turn, next, state, events, nav) = {
            let mut x = lock(&self.shared);
            (
                x.turn,
                x.next.take(),
                x.state.clone(),
                std::mem::take(&mut x.events),
                std::mem::take(&mut x.nav),
            )
        };
        let changed = next.is_some();
        if let Some(Next(parts)) = next {
            self.view = parts.map(UiParts::view).transpose()?;
        }
        let Some(view) = self.view.as_mut() else {
            return Ok(None);
        };
        let state = state.unwrap_or_default();
        view.navigate(&nav);
        let mut out = view.frame(&state, size, &events);
        if let Some(error) = out.error {
            return Err(AtlasError::Internal(format!(
                "the game interface could not be built: {error}"
            )));
        }
        if changed {
            // The texture of the presenter holds the interface of the scene before.
            let pixels = |n: u32| i32::try_from(n).unwrap_or(i32::MAX);
            let (w, h) = (pixels(size.0), pixels(size.1));
            out.damage = vec![PhysRect { x: 0, y: 0, w, h }];
        }
        let mut x = lock(&self.shared);
        if x.turn == turn {
            x.clicks.extend(out.clicks);
        }
        Ok(Some(out.damage))
    }

    #[cfg(feature = "window")]
    /// The view, whose surface holds the picture of the last [`UiPaint::paint`].
    pub(crate) fn view(&self) -> Option<&GameUiView> {
        self.view.as_ref()
    }

    /// Lays the picture of the last [`UiPaint::paint`] over `pixels` (RGBA8, rows of `width`
    /// pixels): where the interface is transparent the scene shows.
    pub(crate) fn over(&self, pixels: &mut [u8], width: u32) {
        if let Some(view) = &self.view {
            let surface = view.surface();
            crate::view_run::blend_over(&surface.data, surface.stride, pixels, width);
        }
    }

    /// Where the picture of the last [`UiPaint::paint`] shows view textures: it is transparent
    /// there, and the scene under it has them laid in ([`crate::frames::draw_mapped`]).
    pub(crate) fn shown(&self) -> Vec<ViewRect> {
        let edges = |r: PhysRect| [r.x, r.y, r.w, r.h];
        let one = |v: ShownView| ViewRect {
            name: v.name,
            rect: edges(v.rect),
            clip: edges(v.clip),
        };
        let views = self.view.as_ref().map(GameUiView::views);
        views.unwrap_or_default().into_iter().map(one).collect()
    }

    /// The picture side alone, for a run with no source side (a captured picture's).
    #[cfg(feature = "capture")]
    pub(crate) fn alone(view: GameUiView) -> Self {
        Self {
            view: Some(view),
            shared: Shared::default(),
        }
    }

    /// Publishes the run's interface `state` and its moves `nav` with no source side (a run
    /// that has no pointer, such as a captured picture's).
    #[cfg(feature = "capture")]
    pub(crate) fn publish(&self, state: Option<UiState>, nav: &[UiNav]) {
        let mut x = lock(&self.shared);
        x.state = state;
        x.nav.extend_from_slice(nav);
    }
}

/// The two sides of a run whose interface, when its scene has one, `view` draws.
#[cfg(feature = "window")]
pub(crate) fn split(view: Option<GameUiView>) -> (UiSide, UiPaint) {
    let shared = Shared::default();
    (
        UiSide {
            shared: Arc::clone(&shared),
            pointer: None,
        },
        UiPaint { view, shared },
    )
}
