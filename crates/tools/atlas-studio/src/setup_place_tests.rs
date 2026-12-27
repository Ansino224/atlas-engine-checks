//! Where the uninstall window and its temporary copy look for a running Hub or Studio
//! (L-install-18): in the install's own state folder and in the person's, whatever folder the
//! install is in. Every place is a folder of the test's own and the registry is in memory.

use atlas_install::{person_states, RunningLock};

use crate::cli::{parse, Command};
use crate::setup::machine::handed_over;
use crate::setup::{view, Screen, Task};
use crate::setup_tests::{click, finish, session, Machine};
use crate::strings::Lang;

#[test]
fn an_uninstall_waits_for_a_hub_that_keeps_its_lock_in_the_persons_folder() {
    let machine = Machine::new("person-lock");
    let _ = machine.uninstall();
    let states = person_states(Some(&machine.dir.join("Person")));
    let task = Task::uninstall(&machine.root(), states.clone(), machine.watch(), None).unwrap();
    let mut s = session(task, machine.shared(), Lang::En);
    let before = machine.state();
    let lock = RunningLock::hold(&states[0], "Atlas Hub").unwrap();
    click(&mut s, &[view::ACTIONS, view::GO]);
    finish(&mut s);
    let Screen::Failed(reason) = s.app().screen() else {
        panic!("{:?}", s.app().screen())
    };
    assert!(reason.starts_with("ATL-INSTALL-0016"), "{reason}");
    assert_eq!(machine.state(), before, "nothing was removed");
    drop(lock);
    click(&mut s, &[view::ACTIONS, view::GO]);
    finish(&mut s);
    assert_eq!(*s.app().screen(), Screen::Done);
}

#[test]
fn the_uninstaller_refuses_before_its_copy_starts() {
    let machine = Machine::new("person-copy");
    let _ = machine.uninstall();
    let root = machine.root();
    let states = person_states(Some(&machine.dir.join("Person")));
    let task = Task::uninstall(&root, states.clone(), machine.watch(), None).unwrap();
    let words = ["--uninstall", "--yes", "--root", &root.to_string_lossy()];
    let Ok(Command::Setup(options)) = parse(&words.map(str::to_owned)) else {
        panic!("the uninstall's arguments")
    };
    let exe = root.join("hub").join("atlas-hub.exe");
    let lock = RunningLock::hold(&states[0], "Atlas Hub").unwrap();
    let mut started = 0;

    let answer = handed_over(&options, &exe, &task, &mut |_| {
        started += 1;
        Ok(())
    });
    let error = answer.expect("the first program answers").unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-INSTALL-0016");
    assert_eq!(started, 0, "no copy starts while a Hub runs");

    drop(lock);
    let answer = handed_over(&options, &exe, &task, &mut |_| {
        started += 1;
        Ok(())
    });
    assert!(matches!(answer, Some(Ok(()))));
    assert_eq!(started, 1);
}
