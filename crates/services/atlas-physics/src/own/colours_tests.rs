//! The colours of the contacts.

use atlas_math::Vec3;

use super::colours::Colours;
use super::contacts::Contact;

fn pairs(list: &[(u32, u32)]) -> Vec<Contact> {
    list.iter()
        .map(|&pair| Contact::new(pair, (pair.0 != 0, true), Vec3::Y))
        .collect()
}

fn colours(contacts: &[Contact]) -> Vec<u8> {
    contacts.iter().map(|c| c.link.colour.unwrap()).collect()
}

#[test]
fn a_chain_on_the_ground_takes_two_colours_and_the_ground_goes_last() {
    // Slot 0 does not move.
    let mut contacts = pairs(&[(0, 1), (0, 4), (1, 2), (2, 3), (3, 4)]);
    let mut colouring = Colours::default();
    colouring.assign(&mut contacts, 5);
    assert_eq!(colours(&contacts), [24, 24, 0, 1, 0]);
    assert_eq!(colouring.order(), [2, 4, 3, 0, 1]);
    assert_eq!((colouring.count(), colouring.serial()), (3, 0));
}

#[test]
fn a_contact_keeps_its_colour_while_it_lasts() {
    let mut colouring = Colours::default();
    let mut contacts = pairs(&[(1, 2), (2, 3), (3, 4)]);
    colouring.assign(&mut contacts, 6);
    assert_eq!(colours(&contacts), [0, 1, 0]);
    // The first is gone and a new one, first in the order, takes what the others leave free.
    contacts[0] = pairs(&[(1, 3)])[0];
    colouring.assign(&mut contacts, 6);
    assert_eq!(colours(&contacts), [2, 1, 0]);
}

#[test]
fn what_finds_no_colour_goes_to_the_serial_one_first_in_the_order() {
    // One body in the middle of thirty others, and standing on ten that do not move.
    let mut list: Vec<(u32, u32)> = (2..32).map(|other| (1, other)).collect();
    list.extend([(0, 1); 10]);
    let mut contacts = pairs(&list);
    let mut colouring = Colours::default();
    colouring.assign(&mut contacts, 32);
    let mut wanted: Vec<u8> = (0..24).collect();
    wanted.extend([32; 6]);
    wanted.extend(24..32);
    wanted.extend([32; 2]);
    assert_eq!(colours(&contacts), wanted);
    assert_eq!((colouring.count(), colouring.serial()), (33, 8));
    let order = colouring.order();
    assert_eq!(order[..8], [24, 25, 26, 27, 28, 29, 38, 39]);
    assert_eq!(order[8..32], (0..24).collect::<Vec<u32>>());
    assert_eq!(order[32..], (30..38).collect::<Vec<u32>>());
    // One that had no colour looks again when there is room.
    contacts.truncate(20);
    contacts.extend(pairs(&[(1, 31)]));
    contacts[20].link.colour = Some(32);
    colouring.assign(&mut contacts, 32);
    assert_eq!(colours(&contacts)[20], 20);
}

#[test]
fn no_two_contacts_of_a_colour_share_a_moving_body() {
    // A grid of bodies, each touching its eight neighbours after it in the grid.
    let mut list = Vec::new();
    for a in 1..200_u32 {
        for step in [1, 7, 8, 9, 49, 50, 56, 57] {
            list.push((a, a + step));
        }
        list.push((0, a));
    }
    let mut contacts = pairs(&list);
    let mut colouring = Colours::default();
    colouring.assign(&mut contacts, 257);
    assert_eq!(colouring.serial(), 0);
    let mut order = colouring.order().to_vec();
    let mut seen = std::collections::BTreeSet::new();
    let mut before = 0;
    for &index in &order {
        let link = contacts[index as usize].link;
        let colour = link.colour.unwrap();
        assert!(colour >= before, "ascending");
        before = colour;
        for body in [link.a, link.b].into_iter().flatten() {
            assert!(seen.insert((colour, body)), "{link:?}");
        }
    }
    order.sort_unstable();
    assert_eq!(order, (0..contacts.len() as u32).collect::<Vec<u32>>());
}
