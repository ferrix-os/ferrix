//! A `netd` and a unit that end at any message between them ([`crate::talk`]), in every
//! order: each is started again, and once nothing is left to read both have the same ring, and
//! `netd` the bell of the unit that runs.

extern crate std;

use std::collections::{BTreeSet, VecDeque};
use std::vec::Vec;

use crate::talk::{Does, End, Heard, does};

/// A ring, by the order they were made in, and the memory it is in.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
struct Ring {
    number: u8,
    memory: u8,
}

/// What is said, either way; a channel by its number.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
enum Said {
    Hello(Option<u8>),
    /// With the bell of the unit's start that says it.
    Ready(u8),
    Again(u8),
    Offer(Ring),
}

/// Both directions of a channel.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Debug, Default)]
struct Queues {
    to_netd: VecDeque<Said>,
    to_unit: VecDeque<Said>,
}

#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Debug, Default)]
struct Netd {
    again: bool,
    talk: Option<u8>,
    offer: Option<Ring>,
    /// The ring in use, and whose bell rings for it.
    ring: Option<(Ring, u8)>,
}

#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Debug, Default)]
struct Unit {
    own: Option<u8>,
    memory: Option<u8>,
    ring: Option<Ring>,
    /// Which start of the unit this is.
    start: u8,
}

/// The whole of it.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Debug, Default)]
struct World {
    pair: Queues,
    /// The channels made by `AGAIN`, by number; what is on one goes with either end.
    own: Vec<Queues>,
    netd: Netd,
    unit: Unit,
    rings: u8,
    memories: u8,
    /// Which start of the unit had each memory in use.
    had: Vec<(u8, u8)>,
    /// How often one may still end.
    ends: u8,
}

impl World {
    fn new(ends: u8) -> World {
        let mut world = World {
            ends,
            ..World::default()
        };
        world.pair.to_netd.push_back(Said::Hello(None));
        world
    }

    fn call_again(&mut self) {
        let number = u8::try_from(self.own.len()).expect("few channels");
        self.own.push(Queues::default());
        self.netd = Netd {
            again: true,
            talk: Some(number),
            offer: None,
            ring: None,
        };
        self.pair.to_unit.push_back(Said::Again(number));
    }

    /// The channel `end` is, as `netd` has it.
    fn of_netd(&mut self, end: End) -> Option<&mut Queues> {
        match (end, self.netd.talk) {
            (End::Pair, _) => Some(&mut self.pair),
            (End::Own, Some(number)) => self.own.get_mut(usize::from(number)),
            (End::Own, None) => None,
        }
    }

    /// `netd` reads one message on `end`, if there is one.
    fn netd_reads(&self, end: End) -> Option<World> {
        let mut next = self.clone();
        let said = next.of_netd(end)?.to_netd.pop_front()?;
        let bell = match said {
            Said::Ready(start) => start,
            _ => 0,
        };
        let (heard, memory) = match said {
            Said::Hello(memory) => (
                Heard::Hello {
                    memory: memory.is_some(),
                },
                memory,
            ),
            Said::Ready(_) => (Heard::Ready, None),
            Said::Again(_) | Said::Offer(_) => (Heard::Other, None),
        };
        match does(next.netd.again, next.netd.offer.is_some(), end, heard) {
            Does::CallAgain => next.call_again(),
            Does::Offer { in_memory } => {
                let memory = memory.filter(|_| in_memory).unwrap_or_else(|| {
                    next.memories += 1;
                    next.memories
                });
                next.rings += 1;
                let ring = Ring {
                    number: next.rings,
                    memory,
                };
                (next.netd.offer, next.netd.ring) = (Some(ring), None);
                next.of_netd(end)?.to_unit.push_back(Said::Offer(ring));
            }
            Does::Use => next.netd.ring = next.netd.offer.take().map(|ring| (ring, bell)),
            Does::Pass => {}
            Does::Refuse => panic!("nothing a unit says here is refused: {self:?}"),
        }
        Some(next)
    }

    /// The unit reads one message: the pair's first, then its own channel's.
    fn unit_reads(&self) -> Option<World> {
        let mut next = self.clone();
        let (said, own) = match next.pair.to_unit.pop_front() {
            Some(said) => (said, None),
            None => {
                let own = next.unit.own?;
                let queues = next.own.get_mut(usize::from(own))?;
                (queues.to_unit.pop_front()?, Some(own))
            }
        };
        match said {
            Said::Again(number) => {
                (next.unit.own, next.unit.ring) = (Some(number), None);
                let hello = Said::Hello(next.unit.memory);
                next.own[usize::from(number)].to_netd.push_back(hello);
            }
            Said::Offer(ring) => {
                // NET.8: no memory one start of the unit used is another's.
                let start = next.unit.start;
                let others = next
                    .had
                    .iter()
                    .any(|&(memory, by)| memory == ring.memory && by != start);
                assert!(!others, "another start's memory: {self:?}");
                next.had.push((ring.memory, start));
                next.had.sort_unstable();
                next.had.dedup();
                (next.unit.ring, next.unit.memory) = (Some(ring), Some(ring.memory));
                let queues = match own {
                    Some(own) => &mut next.own[usize::from(own)],
                    None => &mut next.pair,
                };
                queues.to_netd.push_back(Said::Ready(start));
            }
            Said::Hello(_) | Said::Ready(_) => panic!("no netd says this"),
        }
        Some(next)
    }

    /// Everything that may happen next.
    fn nexts(&self) -> Vec<World> {
        let mut nexts: Vec<World> = [
            self.netd_reads(End::Pair),
            self.netd_reads(End::Own),
            self.unit_reads(),
        ]
        .into_iter()
        .flatten()
        .collect();
        if let Some(ends) = self.ends.checked_sub(1) {
            let mut netd = self.clone();
            netd.ends = ends;
            netd.call_again();
            let mut unit = self.clone();
            unit.ends = ends;
            unit.unit = Unit {
                start: self.unit.start + 1,
                ..Unit::default()
            };
            unit.pair.to_netd.push_back(Said::Hello(None));
            nexts.extend([netd, unit]);
        }
        nexts
    }
}

#[test]
fn whichever_side_ends_at_whichever_message_both_have_one_ring_after() {
    let mut seen = BTreeSet::new();
    let mut left = std::vec![World::new(3)];
    let mut quiet = 0;
    while let Some(world) = left.pop() {
        if !seen.insert(world.clone()) {
            continue;
        }
        let nexts = world.nexts();
        let may_still_read = [
            world.netd_reads(End::Pair),
            world.netd_reads(End::Own),
            world.unit_reads(),
        ]
        .iter()
        .any(Option::is_some);
        if !may_still_read {
            quiet += 1;
            assert!(
                world.unit.ring.is_some()
                    && world.unit.ring.map(|ring| (ring, world.unit.start)) == world.netd.ring,
                "not one ring: {world:?}"
            );
        }
        left.extend(nexts);
    }
    assert!(quiet > 100, "only {quiet} ends of {} states", seen.len());
}

/// What a unit has no reason to say: memory with a start on the pair.
#[test]
fn a_start_of_the_unit_brings_no_memory() {
    let hello = Heard::Hello { memory: true };
    assert_eq!(does(false, false, End::Pair, hello), Does::Refuse);
    assert_eq!(does(true, false, End::Pair, hello), Does::Refuse);
    assert_eq!(
        does(true, false, End::Own, hello),
        Does::Offer { in_memory: true }
    );
}

/// NET.4: what is none of a unit's messages, its own declaration above all, is refused by
/// every `netd`, wherever it comes.
#[test]
fn what_no_unit_says_is_refused_by_each_netd() {
    for (again, offered) in [(false, false), (false, true), (true, false), (true, true)] {
        for end in [End::Pair, End::Own] {
            assert_eq!(does(again, offered, end, Heard::Other), Does::Refuse);
        }
    }
}
