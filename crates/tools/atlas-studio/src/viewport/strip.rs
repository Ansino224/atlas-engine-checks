//! The handling of the snap and gizmo size commands of the viewport (studio-ux-v2 TT-2, TT-6);
//! the buttons that run them are in the toolbar row of the title bar (`chrome::toolbar`, CG-1).

use atlas_reflect::Value;

use super::snap::{Snap, StepKind};
use crate::history::settings::GizmoSize;
use crate::panel::{arg_text, Diagnostic, Shared};

/// Applies `snap` and saves it in the person's layer of the open project; a value that does not
/// save (outside its range, an unreadable file) is reported and changes nothing.
pub(super) fn set_snap(shared: &mut Shared, snap: Snap) {
    let root = shared
        .project
        .as_ref()
        .and_then(|p| p.root())
        .map(std::path::Path::to_path_buf);
    if let Some(root) = root {
        if let Err(e) = crate::history::settings::save_snap(&root, &snap) {
            shared.report(Diagnostic::of(&e, None));
            return;
        }
    }
    shared.view.set_snap(snap);
}

/// Makes the gizmo `steps` steps larger (smaller when negative), within 60 to 200 percent, and
/// saves the size in the person's layer of the open project like [`set_snap`].
pub(super) fn set_gizmo_size(shared: &mut Shared, steps: i32) {
    let size = GizmoSize::of_factor(shared.view.gizmo().scale).stepped(steps);
    let root = shared
        .project
        .as_ref()
        .and_then(|p| p.root())
        .map(std::path::Path::to_path_buf);
    if let Some(root) = root {
        if let Err(e) = crate::history::settings::save_gizmo_size(&root, size) {
            shared.report(Diagnostic::of(&e, None));
            return;
        }
    }
    shared.view.gizmo_op(|g| g.scale = size.factor());
}

/// The snap state after `viewport.snap.step` with `args`: `{ kind, value }` sets the step,
/// `{ kind }` takes the next preset; none for an unknown kind.
pub(super) fn stepped(snap: Snap, args: &Value) -> Option<Snap> {
    let kind = StepKind::from_key(&arg_text(args, "kind")?)?;
    let value = match args.field("value") {
        Some(Value::Float(v)) => *v,
        #[expect(clippy::cast_precision_loss, reason = "a step is a small number")]
        Some(Value::Int(v)) => *v as f64,
        _ => snap.next_step(kind),
    };
    Some(snap.with_step(kind, value))
}
