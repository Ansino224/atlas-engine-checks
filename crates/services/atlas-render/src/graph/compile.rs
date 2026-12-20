//! Compilation of a [`FrameGraph`]: validation, fallback choice, ordering, culling, pool slots,
//! render-pass groups and the JSON dump. A child of the `graph` module so it reads the private
//! declaration types directly.

use std::collections::BTreeSet;
use std::fmt::Write as _;

use atlas_core::{err, Result};

use super::{
    Compiled, DeviceCaps, FrameGraph, Group, Kind, PassId, ResourceId, ResourceInfo, Size, TexDesc,
};
use crate::errors::{
    BAD_RESOURCE, CAPABILITY_MISSING, FALLBACK_MISMATCH, PASS_CYCLE, UNWRITTEN_READ,
};

/// The pass that runs in the place of a declared one, and the declared one it replaces.
struct Chosen {
    decl: usize,
    replaces: Option<usize>,
}

impl FrameGraph {
    fn validate_resources(&self) -> Result<()> {
        for r in &self.resources {
            let bad_size = matches!(r.desc.size, Size::Fixed(w, h) if w == 0 || h == 0);
            if ![1, 2, 4, 8].contains(&r.desc.samples) {
                return Err(err!(
                    BAD_RESOURCE,
                    resource = r.name,
                    reason = format!("{} samples (only 1, 2, 4 and 8)", r.desc.samples)
                ));
            }
            if bad_size {
                return Err(err!(
                    BAD_RESOURCE,
                    resource = r.name,
                    reason = "a size of zero pixels"
                ));
            }
        }
        Ok(())
    }

    /// A fallback must name a declared pass, write all that pass writes and read nothing more.
    fn validate_fallbacks(&self) -> Result<()> {
        for fallback in &self.passes {
            let Some(primary_name) = &fallback.fallback_of else {
                continue;
            };
            let mismatch = |reason: String| {
                err!(
                    FALLBACK_MISMATCH,
                    pass = fallback.name,
                    primary = primary_name,
                    reason = reason
                )
            };
            let Some(primary) = self
                .passes
                .iter()
                .find(|p| p.name == *primary_name && p.fallback_of.is_none())
            else {
                return Err(mismatch(format!("there is no pass `{primary_name}`")));
            };
            let writes = fallback.writes();
            if let Some(missing) = primary.writes().iter().find(|w| !writes.contains(w)) {
                return Err(mismatch(format!(
                    "it does not write `{}`",
                    self.resources[missing.0].name
                )));
            }
            if let Some(extra) = fallback
                .samples
                .iter()
                .find(|s| !primary.samples.contains(s))
            {
                return Err(mismatch(format!(
                    "it reads `{}`, which `{primary_name}` does not",
                    self.resources[extra.0].name
                )));
            }
        }
        Ok(())
    }

    /// The passes that will be considered, sorted by declaration: each declared pass, or its
    /// fallback when the device cannot run it.
    fn choose(&self, device: DeviceCaps) -> Vec<Chosen> {
        let mut chosen = Vec::new();
        for (index, pass) in self.passes.iter().enumerate() {
            if pass.fallback_of.is_some() {
                continue;
            }
            if pass.unsupported(device).is_none() {
                chosen.push(Chosen {
                    decl: index,
                    replaces: None,
                });
                continue;
            }
            let spare = self
                .passes
                .iter()
                .enumerate()
                .filter(|(_, f)| f.fallback_of.as_deref() == Some(pass.name.as_str()))
                .find(|(_, f)| f.unsupported(device).is_none());
            match spare {
                Some((f, _)) => chosen.push(Chosen {
                    decl: f,
                    replaces: Some(index),
                }),
                // Kept as declared: it is an error only if something needs it.
                None => chosen.push(Chosen {
                    decl: index,
                    replaces: None,
                }),
            }
        }
        chosen.sort_by_key(|c| c.decl);
        chosen
    }

    /// Compiles the graph for a device.
    ///
    /// # Errors
    /// `ATL-RENDER-0004` for a kept pass that reads a transient nobody writes, `0005` for a
    /// cycle, `0006` for a kept pass the device cannot run and that has no usable fallback,
    /// `0007` for a fallback that does not fit the pass it replaces, `0009` for a resource
    /// that cannot exist.
    pub fn compile(&self, device: DeviceCaps) -> Result<Compiled> {
        self.validate_resources()?;
        self.validate_fallbacks()?;
        let chosen = self.choose(device);
        let pass_of = |position: usize| &self.passes[chosen[position].decl];
        let count = chosen.len();

        // Edges: dependencies[p] = the passes that must run before p.
        let mut dependencies: Vec<BTreeSet<usize>> = vec![BTreeSet::new(); count];
        let mut unwritten: Vec<(usize, ResourceId)> = Vec::new();
        for (r, resource) in self.resources.iter().enumerate() {
            let id = ResourceId(r);
            let writers: Vec<usize> = (0..count)
                .filter(|&p| pass_of(p).writes().contains(&id))
                .collect();
            let readers: Vec<usize> = (0..count)
                .filter(|&p| pass_of(p).samples.contains(&id) && !writers.contains(&p))
                .collect();
            for pair in writers.windows(2) {
                dependencies[pair[1]].insert(pair[0]);
            }
            for &reader in &readers {
                if resource.kind == Kind::History {
                    for &writer in &writers {
                        dependencies[writer].insert(reader);
                    }
                } else if writers.is_empty() && resource.kind == Kind::Transient {
                    unwritten.push((reader, id));
                } else {
                    for &writer in &writers {
                        dependencies[reader].insert(writer);
                    }
                }
            }
        }

        // What is kept: the roots and everything they depend on.
        let is_root = |p: usize| {
            let pass = pass_of(p);
            pass.side_effect
                || pass
                    .writes()
                    .iter()
                    .any(|w| self.outputs.contains(w) || self.resources[w.0].kind == Kind::History)
        };
        let mut needed = vec![false; count];
        let mut stack: Vec<usize> = (0..count).filter(|&p| is_root(p)).collect();
        while let Some(p) = stack.pop() {
            if !needed[p] {
                needed[p] = true;
                stack.extend(dependencies[p].iter().copied());
            }
        }
        if let Some((reader, resource)) = unwritten.iter().find(|(p, _)| needed[*p]) {
            return Err(err!(
                UNWRITTEN_READ,
                pass = pass_of(*reader).name,
                resource = self.resources[resource.0].name
            ));
        }
        if let Some(p) = (0..count).find(|&p| needed[p] && pass_of(p).unsupported(device).is_some())
        {
            let pass = pass_of(p);
            return Err(err!(
                CAPABILITY_MISSING,
                pass = pass.name,
                needs = pass.unsupported(device).unwrap_or_default()
            ));
        }

        // Order: dependencies first, ties by declaration.
        let mut order: Vec<usize> = Vec::new();
        let mut done = vec![false; count];
        while order.len() < needed.iter().filter(|n| **n).count() {
            let next = (0..count)
                .find(|&p| needed[p] && !done[p] && dependencies[p].iter().all(|d| done[*d]));
            let Some(next) = next else {
                let waiting: Vec<&str> = (0..count)
                    .filter(|&p| needed[p] && !done[p])
                    .map(|p| pass_of(p).name.as_str())
                    .collect();
                return Err(err!(PASS_CYCLE, passes = waiting.join(", ")));
            };
            done[next] = true;
            order.push(next);
        }

        Ok(self.assemble(&chosen, &order, &needed))
    }

    fn assemble(&self, chosen: &[Chosen], order: &[usize], needed: &[bool]) -> Compiled {
        let pass_of = |position: usize| &self.passes[chosen[position].decl];
        let culled: Vec<String> = (0..chosen.len())
            .filter(|&p| !needed[p])
            .map(|p| pass_of(p).name.clone())
            .collect();
        let substitutions: Vec<(String, String)> = chosen
            .iter()
            .filter_map(|c| {
                c.replaces.map(|r| {
                    (
                        self.passes[r].name.clone(),
                        self.passes[c.decl].name.clone(),
                    )
                })
            })
            .collect();

        // Lifetimes and slots of the transients that a kept pass touches.
        let mut resources: Vec<ResourceInfo> = self
            .resources
            .iter()
            .map(|_| ResourceInfo {
                lifetime: None,
                slot: None,
            })
            .collect();
        for (at, &p) in order.iter().enumerate() {
            let pass = pass_of(p);
            for r in pass.samples.iter().chain(pass.writes().iter()) {
                if self.resources[r.0].kind == Kind::Transient {
                    let life = resources[r.0].lifetime.get_or_insert((at, at));
                    life.0 = life.0.min(at);
                    life.1 = life.1.max(at);
                }
            }
        }
        let mut alive: Vec<usize> = (0..self.resources.len())
            .filter(|&r| resources[r].lifetime.is_some())
            .collect();
        alive.sort_by_key(|&r| (resources[r].lifetime.map(|l| l.0), r));
        let mut slots: Vec<(TexDesc, usize)> = Vec::new(); // description, last use
        for r in alive {
            let (first, last) = resources[r].lifetime.unwrap_or((0, 0));
            let desc = self.resources[r].desc;
            let found = slots
                .iter()
                .position(|(slot_desc, slot_last)| *slot_desc == desc && *slot_last < first);
            let slot = found.unwrap_or_else(|| {
                slots.push((desc, last));
                slots.len() - 1
            });
            slots[slot].1 = last;
            resources[r].slot = Some(slot);
        }

        // Groups of consecutive passes with the same attachments.
        let mut groups: Vec<Group> = Vec::new();
        for &p in order {
            let pass = pass_of(p);
            let has_attachments = !pass.colors.is_empty() || pass.depth.is_some();
            let same = groups.last().is_some_and(|g| {
                has_attachments
                    && g.colors == pass.colors
                    && g.depth == pass.depth
                    && g.resolve == pass.resolve
            });
            let id = PassId(chosen[p].decl);
            if same {
                if let Some(last) = groups.last_mut() {
                    last.passes.push(id);
                }
            } else {
                groups.push(Group {
                    passes: vec![id],
                    colors: pass.colors.clone(),
                    depth: pass.depth,
                    resolve: pass.resolve,
                });
            }
        }

        let mut compiled = Compiled {
            pass_names: self.passes.iter().map(|p| p.name.clone()).collect(),
            order: order.iter().map(|&p| PassId(chosen[p].decl)).collect(),
            culled,
            substitutions,
            groups,
            resources,
            slot_count: slots.len(),
            json: String::new(),
        };
        compiled.json = self.dump(&compiled);
        compiled
    }

    fn dump(&self, c: &Compiled) -> String {
        let name_of = |r: ResourceId| self.resources[r.0].name.as_str();
        let list = |ids: &[ResourceId]| {
            let names: Vec<String> = ids.iter().map(|r| quoted(name_of(*r))).collect();
            format!("[{}]", names.join(","))
        };
        let optional = |r: Option<ResourceId>| r.map_or("null".to_owned(), |r| quoted(name_of(r)));
        let mut out = String::from("{\"passes\":[");
        for (at, id) in c.order.iter().enumerate() {
            let pass = &self.passes[id.0];
            let group = c
                .groups
                .iter()
                .position(|g| g.passes.contains(id))
                .unwrap_or(0);
            if at > 0 {
                out.push(',');
            }
            let _ = write!(
                out,
                "{{\"name\":{},\"order\":{at},\"group\":{group},\"samples\":{},\"colors\":{},\"depth\":{},\"resolve\":{}}}",
                quoted(&pass.name),
                list(&pass.samples),
                list(&pass.colors),
                optional(pass.depth),
                optional(pass.resolve)
            );
        }
        let strings = |items: Vec<String>| format!("[{}]", items.join(","));
        let _ = write!(
            out,
            "],\"culled\":{},\"substitutions\":{},\"resources\":[",
            strings(c.culled.iter().map(|n| quoted(n)).collect()),
            strings(
                c.substitutions
                    .iter()
                    .map(|(a, b)| format!("[{},{}]", quoted(a), quoted(b)))
                    .collect()
            )
        );
        for (r, resource) in self.resources.iter().enumerate() {
            let info = &c.resources[r];
            let number = |n: Option<usize>| n.map_or("null".to_owned(), |n| n.to_string());
            let size = match resource.desc.size {
                Size::Target => "target".to_owned(),
                Size::Scaled => "scaled".to_owned(),
                Size::Fixed(w, h) => format!("{w}x{h}"),
            };
            if r > 0 {
                out.push(',');
            }
            let _ = write!(
                out,
                "{{\"name\":{},\"kind\":\"{}\",\"format\":\"{:?}\",\"size\":\"{size}\",\"samples\":{},\"first\":{},\"last\":{},\"slot\":{}}}",
                quoted(&resource.name),
                resource.kind.name(),
                resource.desc.format,
                resource.desc.samples,
                number(info.lifetime.map(|l| l.0)),
                number(info.lifetime.map(|l| l.1)),
                number(info.slot)
            );
        }
        let _ = write!(out, "],\"slots\":{}}}", c.slot_count);
        out
    }
}

/// A JSON string.
fn quoted(text: &str) -> String {
    let mut out = String::from("\"");
    for ch in text.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c if u32::from(c) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", u32::from(c));
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}
