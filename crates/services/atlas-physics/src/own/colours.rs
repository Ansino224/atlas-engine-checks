//! The colours of the links: no two links of a colour share a body that the solver moves, so any
//! number of threads solve a colour with one result.
//!
//! A link is what holds one or two moving bodies: a contact today, a joint later. The order comes
//! from the scene alone. A link of two moving bodies keeps its colour while it lasts; a new one
//! takes the lowest free colour, in the order of the list. What finds none is solved first, one
//! after the other, on one thread. The links of one moving body need no colour: they go last, so
//! the ground has the last word, all those of a body one after the other on one thread
//! (ideas of `Box2D` v3 and `Box3D`, read online; section 8 of
//! `docs/design/space-physics/physics-engine.md`).

/// Every colour has a bit of its own.
const COLOURS: u32 = u32::BITS; // fixed: the bits of what a body knows of its links

/// About how many links a thread takes at a time. A colour of no more stays on one thread.
pub(super) const BLOCK: usize = 32; // fixed: changes the time of a step and never its result

/// The bodies of a link that the solver moves, by slot, and its colour.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Link {
    pub(super) a: Option<u32>,
    pub(super) b: Option<u32>,
    /// `None` before [`Colours::assign`], for one moving body, and where none was free.
    pub(super) colour: Option<u8>,
}

impl Link {
    /// The one moving body of a link that has one.
    fn alone(self) -> Option<u32> {
        self.a.xor(self.b)
    }
}

/// The order in which to solve the links of a step.
#[derive(Default)]
pub(super) struct Colours {
    /// For each slot, the colours its links have.
    used: Vec<u32>,
    /// The links, group after group: those without a colour, each colour, those of one body.
    order: Vec<u32>,
    /// The sizes of the blocks of `order`. Blocks of one group share no moving body.
    blocks: Vec<usize>,
    /// How many blocks each group has.
    groups: Vec<usize>,
    serial: usize,
}

impl Colours {
    /// Gives a colour to every link that needs one; `slots` is one more than the highest slot.
    pub(super) fn assign(&mut self, links: &mut [Link], slots: usize) {
        self.used.clear();
        self.used.resize(slots, 0);
        for link in &*links {
            if let (Some(a), Some(b), Some(colour)) = (link.a, link.b, link.colour) {
                self.mark([a, b], colour);
            }
        }
        for link in &mut *links {
            if let (Some(a), Some(b), None) = (link.a, link.b, link.colour) {
                let taken = self.used[a as usize] | self.used[b as usize];
                let lowest = taken.trailing_ones();
                if lowest < COLOURS {
                    link.colour = Some(lowest as u8);
                    self.mark([a, b], lowest as u8);
                }
            }
        }
        self.sort(links);
    }

    fn mark(&mut self, bodies: [u32; 2], colour: u8) {
        for slot in bodies {
            self.used[slot as usize] |= 1 << colour;
        }
    }

    /// Orders the links by group, keeping their order within a colour and within a body.
    fn sort(&mut self, links: &[Link]) {
        const LAST: usize = COLOURS as usize + 1; // fixed: after the serial group and the colours
        let group = |link: &Link| match link.colour {
            Some(colour) => 1 + usize::from(colour),
            None if link.alone().is_some() => LAST,
            None => 0,
        };
        let mut ends = [0_usize; LAST + 1];
        for link in links {
            ends[group(link)] += 1;
        }
        let sizes = ends;
        let mut start = 0;
        for end in &mut ends {
            start += std::mem::replace(end, start);
        }
        self.order.clear();
        self.order.resize(links.len(), 0);
        for (index, link) in (0..).zip(links) {
            let next = &mut ends[group(link)];
            self.order[*next] = index;
            *next += 1;
        }
        self.serial = sizes[0];
        self.blocks.clear();
        self.groups.clear();
        for (group, &size) in sizes.iter().enumerate().filter(|(_, &size)| size > 0) {
            let before = self.blocks.len();
            match group {
                0 => self.blocks.push(size),
                LAST => self.cut_by_body(links, size),
                _ => {
                    let starts = (0..size).step_by(BLOCK);
                    self.blocks.extend(starts.map(|at| BLOCK.min(size - at)));
                }
            }
            self.groups.push(self.blocks.len() - before);
        }
    }

    /// Puts the last `size` links of the order body after body, and cuts them between bodies.
    fn cut_by_body(&mut self, links: &[Link], size: usize) {
        let first = self.order.len() - size;
        let order = &mut self.order[first..];
        let body = |&index: &u32| links[index as usize].alone();
        order.sort_unstable_by_key(|index| (body(index), *index));
        let mut block = 0;
        for links in order.chunk_by(|a, b| body(a) == body(b)) {
            block += links.len();
            if block >= BLOCK {
                self.blocks.push(std::mem::take(&mut block));
            }
        }
        if block > 0 {
            self.blocks.push(block);
        }
    }

    /// The links, group after group.
    pub(super) fn order(&self) -> &[u32] {
        &self.order
    }

    /// The groups, one after the other, each by the sizes of its blocks along [`Self::order`].
    /// The blocks of a group may run at the same time.
    pub(super) fn groups(&self) -> impl Iterator<Item = &[usize]> {
        let mut left = self.blocks.as_slice();
        self.groups.iter().map(move |&count| {
            let (group, rest) = left.split_at(count);
            left = rest;
            group
        })
    }

    /// How many groups the last step had.
    pub(super) fn count(&self) -> usize {
        self.groups.len()
    }

    /// How many links of the last step found no free colour.
    pub(super) fn serial(&self) -> usize {
        self.serial
    }

    /// The most blocks in a group.
    pub(super) fn widest(&self) -> usize {
        self.groups.iter().copied().max().unwrap_or(0)
    }
}
