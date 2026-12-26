//! The keyboard half of the widget driver: sliders, tab strips, radio groups, menu titles and
//! open menus (arrows, `Home`, `End`, type-ahead, `Esc`), reading the key events the router
//! delivered.

use atlas_ui_style::component::StateFlags;

use super::driver::{Output, WidgetEvent, Widgets};
use super::range::{fraction, snap};
use super::spec::Behavior;
use crate::input::{Dispatch, InputRouter, Key, KeyEvent, Modifiers};
use crate::key::WidgetKey;
use crate::{UiNode, UiTree};

/// How many steps `PageUp` and `PageDown` move a slider.
const PAGE_STEPS: f64 = 10.0; // fixed: the usual page step of a slider

impl Widgets {
    pub(super) fn key(
        &mut self,
        tree: &mut UiTree,
        router: &mut InputRouter,
        d: &Dispatch,
        k: &KeyEvent,
        out: &mut Output,
    ) {
        let plain = !k.modifiers.contains(Modifiers::CTRL)
            && !k.modifiers.contains(Modifiers::ALT)
            && !k.modifiers.contains(Modifiers::META);
        if k.key == Key::Escape && !self.open.is_empty() {
            self.close_top(tree, router, out);
            return;
        }
        if !plain {
            return;
        }
        if !self.open.is_empty() {
            self.menu_key(tree, router, d, k, out);
            return;
        }
        let Some((key, behavior)) = self.on_path(d).map(|(k, b)| (k, b.clone())) else {
            return;
        };
        match behavior {
            Behavior::Slider { min, max, step } => {
                self.slider_key(tree, key, k.key, [min, max], step, out);
            }
            Behavior::Tab => self.roving(tree, router, key, k.key, true, out),
            Behavior::Radio => self.roving(tree, router, key, k.key, false, out),
            Behavior::MenuTitle { .. } if matches!(k.key, Key::Down | Key::Up) => {
                if let Some(popup) = self.nodes.get(&key).and_then(|n| n.link) {
                    self.open_title(tree, router, key, popup, out);
                }
            }
            _ => {}
        }
    }

    pub(super) fn slider_key(
        &mut self,
        tree: &mut UiTree,
        key: WidgetKey,
        pressed: Key,
        range: [f64; 2],
        step: f64,
        out: &mut Output,
    ) {
        let Some(now) = self.nodes.get(&key).and_then(|n| n.access.value) else {
            return;
        };
        let unit = if step > 0.0 {
            step
        } else {
            (range[1] - range[0]) / 100.0
        }; // fixed: a hundred steps without a grid
        let next = match pressed {
            Key::Left | Key::Down => now - unit,
            Key::Right | Key::Up => now + unit,
            Key::PageDown => now - unit * PAGE_STEPS,
            Key::PageUp => now + unit * PAGE_STEPS,
            Key::Home => range[0],
            Key::End => range[1],
            _ => return,
        };
        self.set_value(tree, key, next, out);
    }

    /// Sets a slider value (snapped to its range and step) and reports it when it changed.
    pub fn set_value(&mut self, tree: &mut UiTree, key: WidgetKey, value: f64, out: &mut Output) {
        let Some(Behavior::Slider { min, max, step }) = self.behavior(key).cloned() else {
            return;
        };
        let v = snap(value, min, max, step);
        if let Some(n) = self.nodes.get_mut(&key) {
            if n.access.value != Some(v) {
                n.access.value = Some(v);
                self.needs_layout = true;
                Self::restyle_slider(tree, key, fraction(v, min, max));
                out.events.push(WidgetEvent::Changed {
                    node: key,
                    value: v,
                });
            }
        }
    }

    /// Sets the flex ratios of the fill and the rest of a slider.
    pub(super) fn restyle_slider(tree: &mut UiTree, key: WidgetKey, frac: f64) {
        let Some(node) = tree.find(key) else { return };
        let kids: Vec<UiNode> = tree.children(node).collect();
        for (i, share) in [(0, frac), (2, 1.0 - frac)] {
            let Some(k) = kids.get(i).copied() else {
                continue;
            };
            if let Some(mut style) = tree.layout_style(k).cloned() {
                style.grow = share as f32;
                let _ = tree.set_layout_style(k, style);
            }
        }
    }

    pub(super) fn roving(
        &mut self,
        tree: &mut UiTree,
        router: &mut InputRouter,
        key: WidgetKey,
        pressed: Key,
        tabs: bool,
        out: &mut Output,
    ) {
        let want = if tabs { Behavior::Tab } else { Behavior::Radio };
        let (_, group) = self.siblings(tree, key, &want);
        let enabled: Vec<WidgetKey> = group
            .into_iter()
            .filter(|k| {
                tree.find(*k)
                    .and_then(|n| tree.flags(n))
                    .is_some_and(|f| !f.contains(StateFlags::DISABLED))
            })
            .collect();
        let Some(here) = enabled.iter().position(|k| *k == key) else {
            return;
        };
        let end = enabled.len() - 1;
        let (back, forth) = if tabs {
            (pressed == Key::Left, pressed == Key::Right)
        } else {
            (
                matches!(pressed, Key::Left | Key::Up),
                matches!(pressed, Key::Right | Key::Down),
            )
        };
        let to = if back {
            if here == 0 {
                end
            } else {
                here - 1
            }
        } else if forth {
            if here == end {
                0
            } else {
                here + 1
            }
        } else if tabs && pressed == Key::Home {
            0
        } else if tabs && pressed == Key::End {
            end
        } else {
            return;
        };
        let target = enabled[to];
        if tabs {
            self.select_tab(tree, router, target, true, out);
        } else {
            self.choose(tree, router, target, true, out);
        }
    }

    pub(super) fn menu_key(
        &mut self,
        tree: &mut UiTree,
        router: &mut InputRouter,
        d: &Dispatch,
        k: &KeyEvent,
        out: &mut Output,
    ) {
        let Some(top) = self.open.last().map(|o| (o.popup, o.opener)) else {
            return;
        };
        let focused = router.focused().filter(|f| d.path.contains(f));
        let depth = self.open.len();
        match k.key {
            Key::Right => {
                let sub = focused.and_then(|f| {
                    matches!(
                        self.nodes.get(&f).map(|n| &n.behavior),
                        Some(Behavior::MenuItem {
                            submenu: Some(_),
                            ..
                        })
                    )
                    .then_some(f)
                });
                if let Some(item) = sub {
                    self.open_submenu(tree, router, item, out);
                } else if depth == 1 {
                    self.adjacent_menu(tree, router, top.1, true, out);
                }
            }
            Key::Left => {
                if depth > 1 {
                    self.close_top(tree, router, out);
                } else {
                    self.adjacent_menu(tree, router, top.1, false, out);
                }
            }
            Key::Char(c) if k.modifiers == Modifiers::NONE || k.modifiers == Modifiers::SHIFT => {
                self.typeahead(tree, router, top.0, focused, c, out);
            }
            _ => {}
        }
    }

    /// Opens the menu of the title after or before the one that opened the current menu.
    pub(super) fn adjacent_menu(
        &mut self,
        tree: &mut UiTree,
        router: &mut InputRouter,
        opener: Option<WidgetKey>,
        forward: bool,
        out: &mut Output,
    ) {
        let Some(title) = opener.filter(|o| {
            matches!(
                self.nodes.get(o).map(|n| &n.behavior),
                Some(Behavior::MenuTitle { .. })
            )
        }) else {
            return;
        };
        let (_, titles) = self.siblings(
            tree,
            title,
            &Behavior::MenuTitle {
                popup: crate::key::LocalKey::named(""),
            },
        );
        let Some(pos) = titles.iter().position(|t| *t == title) else {
            return;
        };
        let n = titles.len();
        let next = titles[if forward {
            (pos + 1) % n
        } else {
            (pos + n - 1) % n
        }];
        let Some(popup) = self.nodes.get(&next).and_then(|x| x.link) else {
            return;
        };
        self.close_all(tree, router, out);
        self.open_title(tree, router, next, popup, out);
    }

    pub(super) fn typeahead(
        &mut self,
        tree: &mut UiTree,
        router: &mut InputRouter,
        popup: WidgetKey,
        focused: Option<WidgetKey>,
        c: char,
        out: &mut Output,
    ) {
        let Some(pnode) = tree.find(popup) else {
            return;
        };
        let want = c.to_lowercase().next().unwrap_or(c);
        let items: Vec<WidgetKey> = tree
            .children(pnode)
            .filter_map(|n| tree.key(n))
            .filter(|k| {
                matches!(self.nodes.get(k).map(|n| &n.behavior),
                    Some(Behavior::MenuItem { mnemonic: Some(m), .. }) if m.to_lowercase().next() == Some(want))
            })
            .collect();
        let after = focused
            .and_then(|f| {
                tree.children(pnode)
                    .filter_map(|n| tree.key(n))
                    .position(|k| k == f)
            })
            .unwrap_or(usize::MAX);
        let order: Vec<WidgetKey> = tree.children(pnode).filter_map(|n| tree.key(n)).collect();
        let pick = items
            .iter()
            .find(|k| {
                order
                    .iter()
                    .position(|o| o == *k)
                    .is_some_and(|p| after == usize::MAX || p > after)
            })
            .or_else(|| items.first())
            .copied();
        if let Some(target) = pick {
            let mut sink = Vec::new();
            let _ = router.focus(tree, target, &mut sink);
            out.actions.extend(sink);
        }
    }
}
