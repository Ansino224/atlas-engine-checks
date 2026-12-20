//! The command bridge: nodes declare a command id and arguments; the bridge resolves the
//! `Action::Command` the router emits against a catalog, runs it through a sink, and after each
//! frame sets the DISABLED flag and the tooltip key of the nodes from the availability of their
//! commands. The UI never runs command logic itself.

use std::collections::BTreeMap;

use atlas_core::{err, AtlasError};
use atlas_reflect::Value;
use atlas_ui_style::component::StateFlags;

use super::catalog::{Availability, CommandCatalog, CommandSink};
use super::when::Context;
use crate::errors::COMMAND_UNKNOWN;
use crate::input::{Action, EventKind, InputRouter};
use crate::key::WidgetKey;
use crate::UiTree;

/// What happened to one requested command.
#[derive(Debug)]
pub enum CommandResult {
    /// The sink ran it.
    Ran,
    /// It exists but is not available now; nothing ran.
    Disabled,
    /// Unknown (`ATL-UI-0007`) or the sink failed.
    Failed(AtlasError),
}

#[derive(Debug)]
struct Call {
    id: String,
    args: Value,
    tooltip: Option<String>,
}

/// The commands of the nodes of one surface.
#[derive(Debug, Default)]
pub struct CommandBridge {
    calls: BTreeMap<WidgetKey, Call>,
}

impl CommandBridge {
    /// No bound nodes.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Declares the command (and arguments) of a node; the router gets the id as the node's
    /// command so a click or `Enter` requests it.
    pub fn bind(&mut self, router: &mut InputRouter, key: WidgetKey, id: &str, args: Value) {
        let props = router.props(key).cloned().unwrap_or_default();
        router.set_props(key, props.command(id));
        self.calls.insert(
            key,
            Call {
                id: id.to_owned(),
                args,
                tooltip: None,
            },
        );
    }

    /// Forgets the command of a node that no longer declares one: the bridge drops its call and
    /// the router its command id. `true` when the node had one, so the caller clears the
    /// DISABLED flag the last [`Self::sync`] may have set.
    pub fn unbind(&mut self, router: &mut InputRouter, key: WidgetKey) -> bool {
        let had = self.calls.remove(&key).is_some();
        if let Some(mut props) = router.props(key).cloned() {
            if props.command.take().is_some() {
                router.set_props(key, props);
            }
        }
        had
    }

    /// The nodes that have a command.
    pub fn bound_keys(&self) -> impl Iterator<Item = WidgetKey> + '_ {
        self.calls.keys().copied()
    }

    /// Forgets the nodes that no longer exist.
    pub fn retain_live(&mut self, tree: &UiTree) {
        self.calls.retain(|k, _| tree.find(*k).is_some());
    }

    /// The tooltip key set by the last [`Self::sync`]: the "unavailable" text of a disabled
    /// command, none when it is enabled.
    #[must_use]
    pub fn tooltip_key(&self, key: WidgetKey) -> Option<&str> {
        self.calls.get(&key).and_then(|c| c.tooltip.as_deref())
    }

    /// Sets the DISABLED flag and the tooltip key of every bound node from its command's
    /// availability in this context (an unknown command is disabled too). Run after each frame
    /// and whenever the context changes.
    pub fn sync(&mut self, tree: &mut UiTree, catalog: &dyn CommandCatalog, ctx: &Context) {
        for (key, call) in &mut self.calls {
            let state = catalog.availability(&call.id, ctx);
            InputRouter::set_flag(
                tree,
                *key,
                StateFlags::DISABLED,
                state != Availability::Enabled,
            );
            let tip = if state == Availability::Enabled {
                None
            } else {
                catalog
                    .info(&call.id)
                    .and_then(|i| i.disabled_tooltip_key.as_deref())
            };
            if call.tooltip.as_deref() != tip {
                call.tooltip = tip.map(str::to_owned);
            }
        }
    }

    /// The commands among the actions of the router, in order, each with its arguments: those
    /// of the node whose click or activation preceded it (the nearest node of the click's path
    /// bound to that command, so a click on a bound node's text takes the node's arguments),
    /// none for a shortcut. A host that runs some commands itself (a panel's) takes them from
    /// here, so they get the same arguments as the ones [`Self::run`] gives the sink.
    #[must_use]
    pub fn calls(&self, actions: &[Action]) -> Vec<(String, Value)> {
        let mut out = Vec::new();
        let mut source: Option<&[WidgetKey]> = None;
        for action in actions {
            match action {
                Action::Event(d)
                    if matches!(d.event, EventKind::Click { .. } | EventKind::Activate) =>
                {
                    source = Some(if d.path.is_empty() {
                        std::slice::from_ref(&d.target)
                    } else {
                        &d.path
                    });
                }
                Action::Command(id) => {
                    let args = source
                        .and_then(|path| {
                            path.iter()
                                .rev()
                                .find_map(|k| self.calls.get(k).filter(|c| c.id == *id))
                        })
                        .map_or_else(|| Value::Struct(Vec::new()), |c| c.args.clone());
                    out.push((id.clone(), args));
                    source = None;
                }
                _ => {}
            }
        }
        out
    }

    /// Runs resolved calls (see [`Self::calls`]) through the sink, each if its command is
    /// available in this context.
    pub fn run(
        &self,
        catalog: &dyn CommandCatalog,
        sink: &mut dyn CommandSink,
        ctx: &Context,
        calls: &[(String, Value)],
    ) -> Vec<(String, CommandResult)> {
        calls
            .iter()
            .map(|(id, args)| {
                let result = match catalog.availability(id, ctx) {
                    Availability::Unknown => {
                        CommandResult::Failed(err!(COMMAND_UNKNOWN, id = id.as_str()))
                    }
                    Availability::Disabled => CommandResult::Disabled,
                    Availability::Enabled => match sink.run(id, args) {
                        Ok(()) => CommandResult::Ran,
                        Err(e) => CommandResult::Failed(e),
                    },
                };
                (id.clone(), result)
            })
            .collect()
    }

    /// Resolves the commands among the actions of the router and runs them: [`Self::calls`],
    /// then [`Self::run`].
    pub fn apply(
        &self,
        catalog: &dyn CommandCatalog,
        sink: &mut dyn CommandSink,
        ctx: &Context,
        actions: &[Action],
    ) -> Vec<(String, CommandResult)> {
        self.run(catalog, sink, ctx, &self.calls(actions))
    }
}
