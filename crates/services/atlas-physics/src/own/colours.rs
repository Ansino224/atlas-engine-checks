//! The colours of the contacts: no two contacts of a colour share a body that the solver
//! moves, so any number of threads could solve a colour with one result.
//!
//! The order comes from the scene alone. A contact keeps its colour while it lasts; a new one
//! takes the lowest free colour, in the order of the names. The areas of one pair have a colour
//! each. Contacts with a body that does not
//! move have colours of their own that go last, so the ground has the last word. What finds no
//! free colour goes to one serial colour, solved first, where the order of the pairs decides
//! (ideas of `Box2D` v3 and `Box3D`, read online; section 8 of
//! `docs/design/space-physics/physics-engine.md`).

use super::contacts::Contact;

/// The colours of contacts between two moving bodies.
const MOVING: u8 = 24; // fixed: with GROUND, the bits of a u32
/// The colours of contacts with one moving body, after those.
const GROUND: u8 = 8; // fixed: with MOVING, the bits of a u32
/// Every colour with a bit of its own.
const FREE: u8 = MOVING + GROUND; // fixed: the bits of a u32
/// The colour of the contacts that found none.
const SERIAL: u8 = FREE; // fixed: one past the free colours

/// The bodies of a contact that the solver moves, by slot, and its colour.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Link {
    pub(super) a: Option<u32>,
    pub(super) b: Option<u32>,
    /// `None` until the contact has been through [`Colours::assign`].
    pub(super) colour: Option<u8>,
}

/// The order in which to solve the contacts of a step.
#[derive(Default)]
pub(super) struct Colours {
    /// For each slot, the colours its contacts have.
    used: Vec<u32>,
    /// The contacts, colour after colour: the serial one, then the others in ascending order.
    order: Vec<u32>,
    count: usize,
    serial: usize,
}

impl Colours {
    /// Gives every contact a colour; `slots` is one more than the highest slot.
    pub(super) fn assign(&mut self, contacts: &mut [Contact], slots: usize) {
        self.used.clear();
        self.used.resize(slots, 0);
        for contact in &*contacts {
            let link = contact.link;
            if let Some(colour) = link.colour.filter(|&colour| colour < FREE) {
                self.mark(link, colour);
            }
        }
        for contact in &mut *contacts {
            let link = &mut contact.link;
            if link.colour.is_none_or(|colour| colour >= FREE) {
                let colour = self.lowest(*link);
                link.colour = Some(colour);
                if colour < FREE {
                    self.mark(*link, colour);
                }
            }
        }
        self.sort(contacts);
    }

    fn mark(&mut self, link: Link, colour: u8) {
        for slot in [link.a, link.b].into_iter().flatten() {
            self.used[slot as usize] |= 1 << colour;
        }
    }

    /// The lowest colour of its kind that no contact of its bodies has.
    fn lowest(&self, link: Link) -> u8 {
        let used = |slot: Option<u32>| slot.map_or(0, |slot| self.used[slot as usize]);
        let taken = used(link.a) | used(link.b);
        let mut colours = if link.a.is_some() && link.b.is_some() {
            0..MOVING
        } else {
            MOVING..FREE
        };
        colours
            .find(|colour| taken >> colour & 1 == 0)
            .unwrap_or(SERIAL)
    }

    /// Orders the contacts by colour, keeping the order of their pairs within one.
    fn sort(&mut self, contacts: &[Contact]) {
        // The serial colour first: what is solved last holds best.
        let place = |contact: &Contact| match contact.link.colour {
            Some(colour) if colour < FREE => 1 + usize::from(colour),
            _ => 0,
        };
        let mut starts = [0_usize; FREE as usize + 1];
        for contact in contacts {
            starts[place(contact)] += 1;
        }
        self.serial = starts[0];
        self.count = starts.iter().filter(|&&size| size > 0).count();
        let mut start = 0;
        for size in &mut starts {
            start += std::mem::replace(size, start);
        }
        self.order.clear();
        self.order.resize(contacts.len(), 0);
        for (index, contact) in (0..).zip(contacts) {
            let next = &mut starts[place(contact)];
            self.order[*next] = index;
            *next += 1;
        }
    }

    /// The contacts, colour after colour.
    pub(super) fn order(&self) -> &[u32] {
        &self.order
    }

    /// How many colours the last step had, the serial one included.
    pub(super) fn count(&self) -> usize {
        self.count
    }

    /// How many contacts of the last step found no free colour.
    pub(super) fn serial(&self) -> usize {
        self.serial
    }
}
