use std::time::Duration;

use atlas_math::fnv1a64;

use crate::connection::{FOLLOWED, WINDOW};
use crate::packet::{Packet, Part};
use crate::{
    errors, Conditions, Connection, Event, Link, LinkEnd, Transport, DEFAULT_BYTES, INPUT_LIMIT,
    INPUT_TICKS, LOOSE_LIMIT, MAX_DATAGRAM,
};

/// The bad connection of the proof: 30 percent lost, and repeats and disorder.
pub(crate) const BAD: Conditions = Conditions {
    delay: Duration::from_millis(40),
    jitter: Duration::from_millis(20),
    loss: 30,
    repeat: 10,
    disorder: 10,
    damage: 0,
};

/// The time between two ticks.
const TICK: Duration = Duration::from_micros(16_667);

/// Two connections over a link, in one thread.
pub(crate) struct Pair {
    pub a: Connection,
    pub b: Connection,
    a_end: LinkEnd,
    b_end: LinkEnd,
    now: Duration,
    /// A hash of every byte that was sent, in order.
    sent: u64,
}

impl Pair {
    pub(crate) fn new(seed: u64, conditions: Conditions) -> Self {
        let link = Link::new(seed, conditions);
        Self {
            a: Connection::new(1, DEFAULT_BYTES),
            b: Connection::new(1, DEFAULT_BYTES),
            a_end: link.end(),
            b_end: link.end(),
            now: Duration::ZERO,
            sent: 0,
        }
    }

    /// One tick of both: what each was told.
    pub(crate) fn tick(&mut self) -> (Vec<Event>, Vec<Event>) {
        self.now += TICK;
        let (now, a, b) = (self.now, &mut self.a_end, &mut self.b_end);
        let to_a = side(now, &mut self.a, a, b, &mut self.sent);
        let to_b = side(now, &mut self.b, b, a, &mut self.sent);
        (to_a, to_b)
    }
}

fn side(
    now: Duration,
    connection: &mut Connection,
    here: &mut LinkEnd,
    there: &LinkEnd,
    sent: &mut u64,
) -> Vec<Event> {
    let mut events = Vec::new();
    let mut buffer = [0; MAX_DATAGRAM];
    while let Some((_, length)) = here.take(now, &mut buffer) {
        connection
            .receive(now, &buffer[..length], &mut events)
            .unwrap();
    }
    connection.update(now, &mut events);
    let mut bytes = Vec::new();
    while connection.write(now, &[], &mut bytes).unwrap().is_some() {
        here.send(now, there.address(), &bytes).unwrap();
        bytes.extend(sent.to_le_bytes());
        *sent = fnv1a64(&bytes);
    }
    events
}

const START: Duration = Duration::ZERO;

fn ms(count: u64) -> Duration {
    Duration::from_millis(count)
}

fn connection() -> Connection {
    Connection::new(1, 10_000_000)
}

/// The next datagram of a connection, with this state.
fn datagram(from: &mut Connection, now: Duration, state: &[u8]) -> Vec<u8> {
    let mut bytes = Vec::new();
    from.write(now, state, &mut bytes).unwrap().unwrap();
    bytes
}

fn receive(to: &mut Connection, now: Duration, bytes: &[u8]) -> Vec<Event> {
    let mut events = Vec::new();
    to.receive(now, bytes, &mut events).unwrap();
    events
}

fn update(connection: &mut Connection, now: Duration) -> Vec<Event> {
    let mut events = Vec::new();
    connection.update(now, &mut events);
    events
}

fn inputs(events: &[Event]) -> Vec<u64> {
    let ticks = events.iter().filter_map(|event| match event {
        Event::Input { tick, .. } => Some(*tick),
        _ => None,
    });
    ticks.collect()
}

/// A run with every channel in use on both sides.
fn busy_run(seed: u64) -> (u64, Vec<Event>) {
    let mut pair = Pair::new(seed, BAD);
    let mut told = Vec::new();
    for tick in 0..600_u64 {
        let bytes = tick.to_le_bytes();
        pair.a.send_input(tick, &bytes[..4]).unwrap();
        if tick % 7 == 0 {
            pair.a.send_loose(&bytes).unwrap();
            pair.b
                .send_reliable(&bytes.repeat(tick as usize % 200))
                .unwrap();
        }
        let (a, b) = pair.tick();
        told.extend(a);
        told.extend(b);
    }
    (pair.sent, told)
}

#[test]
fn the_same_seed_gives_the_same_bytes() {
    let (bytes, events) = busy_run(5);
    assert_eq!((bytes, events.clone()), busy_run(5));
    assert_ne!(bytes, busy_run(6).0);
    assert!(events.iter().any(|event| matches!(event, Event::Lost(_))));
}

#[test]
fn an_old_loose_message_is_dropped() {
    let (mut a, mut b) = (connection(), connection());
    let mut sent = Vec::new();
    for message in [&b"one"[..], b"two", b"three"] {
        a.send_loose(message).unwrap();
        a.send_loose(b"beside").unwrap();
        sent.push(datagram(&mut a, START, b"state"));
    }
    let loose = |events: Vec<Event>| {
        let loose = events
            .into_iter()
            .filter(|event| matches!(event, Event::Loose(_)));
        loose.collect::<Vec<_>>()
    };
    let both = |first: &[u8]| {
        [
            Event::Loose(first.to_vec()),
            Event::Loose(b"beside".to_vec()),
        ]
    };
    assert_eq!(loose(receive(&mut b, START, &sent[1])), both(b"two"));
    let late = receive(&mut b, START, &sent[0]);
    let state = Event::State {
        number: 1,
        bytes: b"state".to_vec(),
    };
    assert_eq!(
        late,
        [state],
        "its state is handed over, since its arrival is told"
    );
    assert_eq!(loose(receive(&mut b, START, &sent[2])), both(b"three"));
}

#[test]
fn a_datagram_is_lost_after_three_later_ones() {
    let (mut a, mut b) = (connection(), connection());
    let sent: Vec<_> = (0..5).map(|_| datagram(&mut a, START, b"s")).collect();
    for (at, wanted) in [
        (1, vec![Event::Acknowledged(2)]),
        (2, vec![Event::Acknowledged(3)]),
        (3, vec![Event::Acknowledged(4), Event::Lost(1)]),
        (4, vec![Event::Acknowledged(5)]),
    ] {
        receive(&mut b, START, &sent[at]);
        let answer = datagram(&mut b, START, &[]);
        assert_eq!(receive(&mut a, START, &answer), wanted);
    }
    receive(&mut b, START, &sent[0]);
    let answer = datagram(&mut b, START, &[]);
    assert_eq!(
        receive(&mut a, START, &answer),
        [],
        "it was told as lost already"
    );
}

#[test]
fn an_earlier_datagram_does_not_make_a_later_one_lost() {
    let (mut a, mut b) = (connection(), connection());
    let sent: Vec<_> = (0..5).map(|_| datagram(&mut a, START, b"s")).collect();
    for bytes in &sent[..4] {
        receive(&mut b, START, bytes);
    }
    let answer = datagram(&mut b, START, &[]);
    let told = receive(&mut a, START, &answer);
    assert_eq!(told, [1, 2, 3, 4].map(Event::Acknowledged));
    receive(&mut b, START, &sent[4]);
    let answer = datagram(&mut b, START, &[]);
    assert_eq!(receive(&mut a, START, &answer), [Event::Acknowledged(5)]);
}

#[test]
fn an_acknowledgement_is_told_once() {
    let (mut a, mut b) = (connection(), connection());
    let first = datagram(&mut a, START, b"s");
    receive(&mut b, START, &first);
    let one = datagram(&mut b, START, b"t");
    let two = datagram(&mut b, START, b"t");
    let state = |number| Event::State {
        number,
        bytes: b"t".to_vec(),
    };
    assert_eq!(
        receive(&mut a, START, &one),
        [Event::Acknowledged(1), state(1)]
    );
    assert_eq!(receive(&mut a, START, &two), [state(2)]);
    assert_eq!(receive(&mut a, START, &two), [], "a repeat says nothing");
    assert_eq!(update(&mut a, Duration::from_mins(1)), []);
}

#[test]
fn a_datagram_is_lost_after_one_and_a_half_round_trips() {
    let (mut a, mut b) = (connection(), connection());
    datagram(&mut a, START, b"s");
    assert_eq!(update(&mut a, ms(300)), []);
    assert_eq!(
        update(&mut a, ms(301)),
        [Event::Lost(1)],
        "before one was measured"
    );
    assert_eq!(update(&mut a, ms(900)), []);

    assert_eq!(a.round_trip(), None);
    let second = datagram(&mut a, ms(1_000), b"s");
    receive(&mut b, ms(1_100), &second);
    let answer = datagram(&mut b, ms(1_100), &[]);
    receive(&mut a, ms(1_200), &answer);
    assert_eq!(a.round_trip(), Some(ms(200)));
    let third = datagram(&mut a, ms(1_200), b"s");
    receive(&mut b, ms(1_200), &third);
    let answer = datagram(&mut b, ms(1_200), &[]);
    receive(&mut a, ms(1_240), &answer);
    assert_eq!(
        a.round_trip(),
        Some(ms(180)),
        "seven parts of the old, one of the new"
    );

    datagram(&mut a, ms(2_000), b"s");
    assert_eq!(update(&mut a, ms(2_270)), []);
    assert_eq!(update(&mut a, ms(2_271)), [Event::Lost(4)]);
}

#[test]
fn a_late_answer_measures_the_round_trip_and_a_near_one_leaves_time() {
    let (mut a, mut b) = (connection(), connection());
    let first = datagram(&mut a, START, b"s");
    assert_eq!(update(&mut a, ms(500)), [Event::Lost(1)]);
    receive(&mut b, ms(400), &first);
    let answer = datagram(&mut b, ms(400), &[]);
    assert_eq!(receive(&mut a, ms(800), &answer), []);
    assert_eq!(
        a.round_trip(),
        Some(ms(800)),
        "so the next ones are waited for"
    );

    let (mut a, mut b) = (connection(), connection());
    let first = datagram(&mut a, START, b"s");
    receive(&mut b, START, &first);
    let answer = datagram(&mut b, START, &[]);
    receive(&mut a, START, &answer);
    assert_eq!(a.round_trip(), Some(START));
    datagram(&mut a, START, b"s");
    assert_eq!(
        update(&mut a, ms(100)),
        [],
        "the other side answers with its next send"
    );
    assert_eq!(update(&mut a, ms(101)), [Event::Lost(2)]);
}

#[test]
fn an_answer_is_not_answered() {
    let (mut a, mut b) = (connection(), connection());
    let mut bytes = Vec::new();
    assert_eq!(a.write(START, &[], &mut bytes).unwrap(), None);
    assert!(bytes.is_empty());
    let first = datagram(&mut a, START, b"s");
    receive(&mut b, START, &first);
    let answer = datagram(&mut b, START, &[]);
    assert_eq!(b.write(START, &[], &mut bytes).unwrap(), None, "said once");
    receive(&mut a, START, &answer);
    assert_eq!(a.write(START, &[], &mut bytes).unwrap(), None);
    assert_eq!(
        update(&mut b, Duration::from_mins(1)),
        [],
        "it is not counted as lost"
    );
}

#[test]
fn inputs_go_again_until_they_arrive() {
    let (mut a, mut b) = (connection(), connection());
    let mut sent = Vec::new();
    for tick in 10..13 {
        a.send_input(tick, &[tick as u8]).unwrap();
        sent.push(datagram(&mut a, START, &[]));
    }
    assert_eq!(
        a.write(START, &[], &mut Vec::new()).unwrap(),
        None,
        "once for each send"
    );
    assert_eq!(inputs(&receive(&mut b, START, &sent[1])), [10, 11]);
    assert_eq!(inputs(&receive(&mut b, START, &sent[0])), []);
    let answer = datagram(&mut b, START, &[]);
    receive(&mut a, START, &answer);
    a.send_input(13, &[]).unwrap();
    let next = datagram(&mut a, START, &[]);
    let packet = Packet::read(&next).unwrap();
    let Part::Input(carried) = &packet.parts[0] else {
        panic!("no input")
    };
    let ticks: Vec<_> = carried.iter().map(|input| input.tick).collect();
    assert_eq!(ticks, [12, 13], "what arrived does not go again");
    assert_eq!(inputs(&receive(&mut b, START, &sent[2])), [12]);
    let last = inputs(&receive(&mut b, START, &next));
    assert_eq!(last, [13], "a tick is handed over once");
}

#[test]
fn a_lost_input_goes_again_without_a_new_one() {
    let (mut a, mut b) = (connection(), connection());
    a.send_input(1, b"x").unwrap();
    datagram(&mut a, START, &[]);
    update(&mut a, ms(400));
    let again = datagram(&mut a, ms(400), &[]);
    assert_eq!(inputs(&receive(&mut b, ms(400), &again)), [1]);
}

#[test]
fn only_the_last_ticks_of_input_are_kept() {
    let mut a = connection();
    for tick in 0..100 {
        a.send_input(tick, &[0; INPUT_LIMIT]).unwrap();
    }
    assert!(a.room(START) >= 58, "all of them leave some room");
    let mut b = connection();
    let first = datagram(&mut a, START, &[]);
    let ticks: Vec<_> = (100 - INPUT_TICKS..100).collect();
    assert_eq!(inputs(&receive(&mut b, START, &first)), ticks);
    a.send_input(99 + INPUT_TICKS, &[]).unwrap();
    let jump = datagram(&mut a, START, &[]);
    assert_eq!(inputs(&receive(&mut b, START, &jump)), [99 + INPUT_TICKS]);

    for tick in [99, 99 + INPUT_TICKS] {
        let error = a.send_input(tick, &[]).unwrap_err();
        assert_eq!(error.code(), errors::INPUT_ORDER.code);
    }
}

#[test]
fn the_window_refuses_repeats_and_old_numbers() {
    let (mut a, mut b) = (connection(), connection());
    let sent: Vec<_> = (0..WINDOW as u64 + 2)
        .map(|number| datagram(&mut a, ms(number), &number.to_le_bytes()))
        .collect();
    // Number 257 is the newest: 2 is the last inside the window, 1 is outside.
    assert_eq!(receive(&mut b, START, &sent[256]).len(), 1);
    assert_eq!(receive(&mut b, START, &sent[0]), []);
    assert_eq!(receive(&mut b, START, &sent[1]).len(), 1);
    assert_eq!(receive(&mut b, START, &sent[1]), []);
    assert_eq!(receive(&mut b, START, &sent[256]), []);
    assert_eq!(receive(&mut b, START, &sent[255]).len(), 1);
    let answer = datagram(&mut b, START, &[]);
    let told = Packet::read(&answer).unwrap().acknowledged;
    assert_eq!((told.newest, told.mask), (257, 1));
}

#[test]
fn what_cannot_be_is_refused_and_changes_nothing() {
    let (mut a, mut b) = (connection(), connection());
    let mut other = Connection::new(2, DEFAULT_BYTES);
    let of_another = datagram(&mut other, START, b"s");
    let first = datagram(&mut a, START, b"s");
    receive(&mut b, START, &first);
    let answer = datagram(&mut b, START, b"s");
    let mut never_sent = answer.clone();
    never_sent[13] = 2;
    for bytes in [&of_another[..], &never_sent, b""] {
        let mut events = Vec::new();
        let error = a.receive(START, bytes, &mut events).unwrap_err();
        assert_eq!(error.code(), errors::DATAGRAM_DAMAGED.code);
        assert_eq!(events, []);
    }
    assert_eq!(
        receive(&mut a, START, &answer).len(),
        2,
        "the good one still counts"
    );
}

#[test]
fn loose_messages_wait_up_to_a_limit() {
    let (mut a, mut b) = (connection(), connection());
    for number in 0..100_u8 {
        a.send_loose(&[number; LOOSE_LIMIT]).unwrap();
    }
    assert_eq!(a.kept().0, 16 * LOOSE_LIMIT, "16 KB hold 16 of them");
    let mut came = Vec::new();
    let mut bytes = Vec::new();
    while a.write(START, &[], &mut bytes).unwrap().is_some() {
        came.extend(receive(&mut b, START, &bytes));
    }
    let wanted: Vec<_> = (84..100_u8)
        .map(|n| Event::Loose(vec![n; LOOSE_LIMIT]))
        .collect();
    assert_eq!(came, wanted, "the newest stay");
    for _ in 0..1_000 {
        a.send_loose(&[]).unwrap();
    }
    let packet = datagram(&mut a, START, &[]);
    assert_eq!(receive(&mut b, START, &packet).len(), 256);
}

#[test]
fn the_budget_of_a_connection_is_kept_with_everything_counted() {
    let mut a = Connection::new(1, 10_000);
    let mut bytes = Vec::new();
    let mut sent = 0;
    for tick in 0..=600_u32 {
        let now = TICK * tick;
        while a.room(now) > 0 {
            let state = [0; 100];
            a.write(now, &state, &mut bytes).unwrap().unwrap();
            sent += bytes.len() + 16 + 28;
        }
        assert_eq!(a.write(now, b"s", &mut bytes).unwrap(), None);
        assert!(bytes.is_empty());
    }
    let allowed = 10_000 * 10 + 1_000;
    assert!((allowed - 200..allowed + 200).contains(&sent), "{sent}");
}

#[test]
fn losses_make_a_connection_slower() {
    let mut pair = Pair::new(3, BAD);
    for number in 0..600_u32 {
        if pair.a.fits_reliable(100) {
            pair.a.send_reliable(&[number as u8; 100]).unwrap();
        }
        pair.tick();
    }
    assert!(pair.a.bytes_per_second() < DEFAULT_BYTES / 2);
    assert!(pair.a.round_trip().unwrap() >= ms(80));
}

#[test]
fn no_more_is_sent_than_can_be_followed() {
    let mut a = Connection::new(1, u32::MAX);
    let mut bytes = Vec::new();
    for _ in 0..FOLLOWED {
        a.write(START, b"s", &mut bytes).unwrap().unwrap();
    }
    assert_eq!(a.room(START), 0);
    assert_eq!(a.write(START, b"s", &mut bytes).unwrap(), None);
    assert_eq!(update(&mut a, ms(400)).len(), FOLLOWED);
    for _ in 0..FOLLOWED {
        a.write(ms(400), b"s", &mut bytes).unwrap().unwrap();
    }
    assert_eq!(a.write(ms(400), b"s", &mut bytes).unwrap(), None);
}

/// A number is the nonce of the seal, so one that comes twice gives a secret away.
#[test]
fn a_number_is_never_written_twice() {
    let mut connection = Connection::new(1, DEFAULT_BYTES);
    let mut bytes = Vec::new();
    let mut last = 0;
    let mut check = |number: u64, bytes: &[u8]| {
        assert!(number > last, "{number} after {last}");
        assert_eq!(Packet::read(bytes).unwrap().number, number);
        last = number;
    };
    for tick in 0..50 {
        connection.send_input(tick, b"input").unwrap();
        let now = TICK * tick as u32;
        let number = connection.write(now, &[], &mut bytes).unwrap().unwrap();
        check(number, &bytes);
        check(connection.write_empty(&mut bytes), &bytes);
    }
    while connection.send_reliable(&[0; 1_000]).is_ok() {}
    assert!(connection.has_ended());
    check(connection.write_empty(&mut bytes), &bytes);
    check(connection.write_empty(&mut bytes), &bytes);
}
