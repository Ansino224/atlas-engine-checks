//! Engine modules and resolution of their order.

use std::collections::HashMap; // api-style: allow(hash) key lookups only, never iterated

use crate::errors::MISSING_SERVICE;
use crate::{err, AtlasError, FixedTime, Profile, Resources, Result};

/// Shared state that modules receive on every call.
pub struct Context {
    /// Fixed-step clock.
    pub time: FixedTime,
    /// Global resources.
    pub resources: Resources,
    pub(crate) exit: Option<i32>,
}

impl Context {
    /// Requests that the run end when the current tick finishes, with the given exit code.
    /// If several modules request it in the same tick, the first one wins.
    pub fn request_exit(&mut self, code: i32) {
        self.exit.get_or_insert(code);
    }

    /// Returns the requested exit code, if any module has requested one.
    #[must_use]
    pub fn exit_requested(&self) -> Option<i32> {
        self.exit
    }
}

/// Functional unit of the engine with declared dependencies.
pub trait Module {
    /// Returns the unique name of the module.
    fn name(&self) -> &'static str;

    /// Returns the names of the modules that must start first.
    fn dependencies(&self) -> &'static [&'static str] {
        &[]
    }

    /// Returns the services this module provides (`"window"`, `"audio-device"`). Several modules
    /// may provide one service unless one of them declares itself [`incompatible`](Self::incompatible)
    /// with it.
    fn provides(&self) -> &'static [&'static str] {
        &[]
    }

    /// Returns the services this module needs: every module that provides one starts first, and
    /// the module is skipped (like one whose dependency was skipped) when every provider is.
    /// Asking for a service by what it is, not by who provides it, lets a headless profile
    /// swap the module behind it.
    fn requires(&self) -> &'static [&'static str] {
        &[]
    }

    /// Returns the services this module cannot run beside: if another active module provides
    /// one, the app does not start.
    fn incompatible(&self) -> &'static [&'static str] {
        &[]
    }

    /// Returns the boot profiles the module works in. All by default; a graphics, audio or
    /// input module declares only `Full` and `Editor`, and is skipped (with its dependents)
    /// in the rest.
    fn profiles(&self) -> &'static [Profile] {
        &Profile::ALL
    }

    /// Called once at startup, after the dependencies have started.
    ///
    /// # Errors
    /// An error aborts startup and shuts down the modules already started.
    fn init(&mut self, _ctx: &mut Context) -> Result<()> {
        Ok(())
    }

    /// Polled after every module's `init` until it returns `true`, for a module whose set-up
    /// finishes later (opening a graphics device, connecting to a service). A module that said
    /// `true` is not asked again. If a module is not ready within the app's wait
    /// ([`AppBuilder::ready_timeout`](crate::AppBuilder::ready_timeout)) the start fails with
    /// `ATL-CORE-0018`.
    ///
    /// # Errors
    /// An error aborts startup and shuts down the modules already started.
    fn ready(&mut self, _ctx: &mut Context) -> Result<bool> {
        Ok(true)
    }

    /// Called once, in startup order, after every module is ready: the place to use what the
    /// others set up in `init`.
    ///
    /// # Errors
    /// An error aborts startup and shuts down the modules already started.
    fn finish(&mut self, _ctx: &mut Context) -> Result<()> {
        Ok(())
    }

    /// Called once, in startup order, after every module has finished: drop what only start-up
    /// needed.
    fn cleanup(&mut self, _ctx: &mut Context) {}

    /// Called on every fixed step.
    ///
    /// # Errors
    /// An error stops the current step and is returned to whoever ran it.
    fn update(&mut self, _ctx: &mut Context) -> Result<()> {
        Ok(())
    }

    /// Called once at shutdown, in reverse startup order.
    fn shutdown(&mut self, _ctx: &mut Context) {}
}

/// The modules that provide `service`, in registration order.
pub(crate) fn providers_of(modules: &[Box<dyn Module>], service: &str) -> Vec<usize> {
    modules
        .iter()
        .enumerate()
        .filter(|(_, m)| m.provides().contains(&service))
        .map(|(i, _)| i)
        .collect()
}

/// Computes the startup order: dependencies and providers of required services first and,
/// among ready modules, registration order.
///
/// # Errors
/// `DuplicateModule`, `MissingDependency`, `DependencyCycle`, or `ATL-CORE-0016` for a required
/// service that nobody provides.
pub(crate) fn resolve_order(modules: &[Box<dyn Module>]) -> Result<Vec<usize>> {
    let mut index = HashMap::new();
    for (i, m) in modules.iter().enumerate() {
        if index.insert(m.name(), i).is_some() {
            return Err(AtlasError::DuplicateModule(m.name()));
        }
    }
    let mut deps: Vec<Vec<usize>> = Vec::with_capacity(modules.len());
    for (i, m) in modules.iter().enumerate() {
        let mut list = Vec::new();
        for &d in m.dependencies() {
            let j = *index.get(d).ok_or(AtlasError::MissingDependency {
                module: m.name(),
                missing: d,
            })?;
            list.push(j);
        }
        for &service in m.requires() {
            let providers = providers_of(modules, service);
            if providers.is_empty() {
                return Err(err!(MISSING_SERVICE, module = m.name(), service = service));
            }
            // A module that provides its own requirement does not wait for itself.
            list.extend(providers.into_iter().filter(|&j| j != i));
        }
        deps.push(list);
    }
    let mut pending: Vec<usize> = (0..modules.len()).collect();
    let mut order: Vec<usize> = Vec::with_capacity(modules.len());
    while !pending.is_empty() {
        let ready = pending
            .iter()
            .position(|&i| deps[i].iter().all(|d| order.contains(d)));
        match ready {
            Some(pos) => order.push(pending.remove(pos)),
            None => return Err(AtlasError::DependencyCycle(modules[pending[0]].name())),
        }
    }
    Ok(order)
}

#[cfg(test)]
mod tests {
    use super::{resolve_order, Module};
    use crate::AtlasError;

    struct M(&'static str, &'static [&'static str]);

    impl Module for M {
        fn name(&self) -> &'static str {
            self.0
        }
        fn dependencies(&self) -> &'static [&'static str] {
            self.1
        }
    }

    fn boxed(list: Vec<M>) -> Vec<Box<dyn Module>> {
        list.into_iter()
            .map(|m| Box::new(m) as Box<dyn Module>)
            .collect()
    }

    fn names(mods: &[Box<dyn Module>], order: &[usize]) -> Vec<&'static str> {
        order.iter().map(|&i| mods[i].name()).collect()
    }

    #[test]
    fn dependencies_come_first_and_ties_keep_registration_order() {
        let mods = boxed(vec![
            M("render", &["window"]),
            M("audio", &[]),
            M("window", &[]),
        ]);
        let order = resolve_order(&mods).unwrap();
        assert_eq!(names(&mods, &order), ["audio", "window", "render"]);
    }

    #[test]
    fn missing_dependency_is_reported() {
        let mods = boxed(vec![M("render", &["window"])]);
        assert!(matches!(
            resolve_order(&mods),
            Err(AtlasError::MissingDependency {
                module: "render",
                missing: "window"
            })
        ));
    }

    #[test]
    fn duplicate_names_are_rejected() {
        let mods = boxed(vec![M("a", &[]), M("a", &[])]);
        assert!(matches!(
            resolve_order(&mods),
            Err(AtlasError::DuplicateModule("a"))
        ));
    }

    #[test]
    fn cycles_are_detected() {
        let mods = boxed(vec![M("a", &["b"]), M("b", &["a"])]);
        assert!(matches!(
            resolve_order(&mods),
            Err(AtlasError::DependencyCycle(_))
        ));
    }

    #[test]
    fn empty_list_is_fine() {
        assert!(resolve_order(&[]).unwrap().is_empty());
    }
}
