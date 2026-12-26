//! The process application id (AUMID) and a window's relaunch properties (WID-3): the
//! invalid-argument surface of ADR 0040 decision 3, and a real set and read back on Windows.

#[cfg(windows)]
use crate::identity::executable_icons;
use crate::identity::{
    app_id, clear_window_relaunch, command_line, relaunch_icon, set_app_id, set_window_relaunch,
    window_relaunch, AppIdError, WindowRelaunch, MAX_APP_ID, MAX_RELAUNCH,
};

/// ADR 0040 decision 3: an id Windows does not take is refused before the call, with what is
/// wrong, and the process id is not changed.
#[test]
fn app_id_rejects_an_empty_or_long_id() {
    assert_eq!(set_app_id(""), Err(AppIdError::Empty));
    let long = "A".repeat(MAX_APP_ID + 1);
    assert_eq!(set_app_id(&long), Err(AppIdError::TooLong(MAX_APP_ID + 1)));
    // Counted in UTF-16 units, as Windows counts: 65 characters outside the basic plane are 130.
    let wide = "\u{1F600}".repeat(65); // lang-ignore: a character outside the basic plane
    assert_eq!(set_app_id(&wide), Err(AppIdError::TooLong(130)));
    for bad in ["Atlas Engine.Hub", "Atlas\tHub", "Atlas\0Hub", "Atlas\nHub"] {
        assert_eq!(set_app_id(bad), Err(AppIdError::Blank), "{bad:?}");
    }
    assert_eq!(MAX_APP_ID, 127, "the documented 128 with its NUL");
}

#[cfg(windows)]
#[test]
fn process_reads_back_its_app_id() {
    let id = "AtlasEngine.GlueTest.Dev";
    assert_eq!(set_app_id(id), Ok(()));
    assert_eq!(app_id(), Ok(Some(id.to_owned())));
    // A refused id leaves the one set.
    assert_eq!(set_app_id(""), Err(AppIdError::Empty));
    assert_eq!(app_id(), Ok(Some(id.to_owned())));
    // The longest id Windows takes reads back whole.
    let longest = format!("Atlas.{}", "A".repeat(MAX_APP_ID - 6));
    assert_eq!(set_app_id(&longest), Ok(()));
    assert_eq!(app_id(), Ok(Some(longest)));
}

#[cfg(not(windows))]
#[test]
fn elsewhere_there_is_no_app_id() {
    assert_eq!(set_app_id("AtlasEngine.Hub"), Err(AppIdError::Unsupported));
    assert_eq!(app_id(), Err(AppIdError::Unsupported));
    assert_eq!(
        set_window_relaunch(1, "AtlasEngine.Hub", "Atlas Hub", &[]),
        Err(AppIdError::Unsupported)
    );
    assert_eq!(window_relaunch(1), Err(AppIdError::Unsupported));
}

/// The relaunch command is read by Windows as `CommandLineToArgvW` splits it: the executable is
/// always quoted, a plain word is not, and a word with a space, a quote or trailing backslashes
/// survives the split whole.
#[test]
fn command_line_quotes_as_windows_reads_it() {
    let words = |w: &[&str]| w.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
    assert_eq!(
        command_line("C:\\A\\atlas-studio.exe", &[]),
        "\"C:\\A\\atlas-studio.exe\""
    );
    assert_eq!(
        command_line("s.exe", &words(&["--project", "D:\\My games\\one"])),
        "\"s.exe\" --project \"D:\\My games\\one\""
    );
    // Backslashes before a quote and at the end of a quoted word are doubled; a quote escaped.
    assert_eq!(
        command_line("s.exe", &words(&["a\\\"b"])),
        "\"s.exe\" \"a\\\\\\\"b\""
    );
    assert_eq!(
        command_line("s.exe", &words(&["C:\\x y\\"])),
        "\"s.exe\" \"C:\\x y\\\\\""
    );
    // A backslash not before a quote stays single, and an empty word is kept as "".
    assert_eq!(
        command_line("s.exe", &words(&["a\\b", ""])),
        "\"s.exe\" a\\b \"\""
    );
}

/// The keys written are the documented ones: `PKEY_AppUserModel_RelaunchCommand` (2),
/// `_RelaunchIconResource` (3), `_RelaunchDisplayNameResource` (4) and `_ID` (5), the id last. A
/// write and a read through the same wrong key would still agree, so the round trip alone does
/// not show it.
#[cfg(windows)]
#[test]
fn relaunch_keys_are_the_documented_ones() {
    assert_eq!(crate::identity::key_ids(), [2, 3, 4, 5]);
}

/// ADR 0040 decision 3 for the window calls: what Windows would not take, or no window, is
/// refused before any call.
#[test]
fn relaunch_rejects_bad_text() {
    let id = "AtlasEngine.GlueTest";
    assert_eq!(
        set_window_relaunch(1, "", "Atlas Studio", &[]),
        Err(AppIdError::Empty)
    );
    assert_eq!(
        set_window_relaunch(1, "A b", "Atlas Studio", &[]),
        Err(AppIdError::Blank)
    );
    assert_eq!(set_window_relaunch(1, id, "", &[]), Err(AppIdError::Empty));
    assert_eq!(
        set_window_relaunch(1, id, "Atlas\0Studio", &[]),
        Err(AppIdError::Nul)
    );
    let nul_arg = vec!["a\0b".to_owned()];
    assert_eq!(
        set_window_relaunch(1, id, "Atlas Studio", &nul_arg),
        Err(AppIdError::Nul)
    );
    let long = vec!["a".repeat(MAX_RELAUNCH)];
    assert!(matches!(
        set_window_relaunch(1, id, "Atlas Studio", &long),
        Err(AppIdError::TooLong(_))
    ));
    assert_eq!(
        set_window_relaunch(0, id, "Atlas Studio", &[]),
        Err(AppIdError::NoWindow)
    );
    assert_eq!(window_relaunch(0), Err(AppIdError::NoWindow));
    assert_eq!(clear_window_relaunch(0), Err(AppIdError::NoWindow));
}

/// The relaunch icon names the executable's first icon only when it holds one.
#[test]
fn relaunch_icon_names_only_an_icon_that_exists() {
    assert_eq!(relaunch_icon("C:\\A\\atlas-studio.exe", 0), None);
    assert_eq!(
        relaunch_icon("C:\\A\\atlas-studio.exe", 1).as_deref(),
        Some("C:\\A\\atlas-studio.exe,0")
    );
    assert_eq!(
        relaunch_icon("s.exe", 6).as_deref(),
        Some("s.exe,0"),
        "the first of several"
    );
}

#[cfg(windows)]
mod window {
    use super::*;

    /// A hidden top-level window of this test, destroyed when dropped. Each test makes its own,
    /// so no test touches a window it did not create.
    pub(super) struct TestWindow(pub(super) isize);

    #[link(name = "user32")]
    extern "system" {
        fn CreateWindowExW(
            ex_style: u32,
            class: *const u16,
            title: *const u16,
            style: u32,
            x: i32,
            y: i32,
            width: i32,
            height: i32,
            parent: isize,
            menu: isize,
            instance: isize,
            param: *mut std::ffi::c_void,
        ) -> isize;
        fn DestroyWindow(window: isize) -> i32;
    }

    /// `WS_OVERLAPPEDWINDOW` without `WS_VISIBLE`: a top-level window that is never shown.
    const OVERLAPPED: u32 = 0x00CF_0000; // fixed: WS_OVERLAPPEDWINDOW of the Windows API

    impl TestWindow {
        #[expect(unsafe_code, reason = "the test's own window, user32 (ADR 0040)")]
        pub(super) fn new() -> Self {
            let class: Vec<u16> = "STATIC\0".encode_utf16().collect();
            let title: Vec<u16> = "atlas-glue-test\0".encode_utf16().collect();
            // SAFETY: both strings are NUL-terminated and alive for the call; STATIC is a system
            // class, so no instance or creation data is needed. The handle is checked below.
            let hwnd = unsafe {
                CreateWindowExW(
                    0,
                    class.as_ptr(),
                    title.as_ptr(),
                    OVERLAPPED,
                    0,
                    0,
                    100,
                    100,
                    0,
                    0,
                    0,
                    std::ptr::null_mut(),
                )
            };
            assert_ne!(hwnd, 0, "the test window was not made");
            Self(hwnd)
        }

        /// Destroys the window now; its handle then names no window.
        #[expect(unsafe_code, reason = "the test's own window, user32 (ADR 0040)")]
        pub(super) fn close(&mut self) {
            if self.0 != 0 {
                // SAFETY: the handle is a window this thread made and has not destroyed yet.
                unsafe { DestroyWindow(self.0) };
                self.0 = 0;
            }
        }
    }

    impl Drop for TestWindow {
        fn drop(&mut self) {
            self.close();
        }
    }

    /// The owner's report of 2026-12-11: the taskbar menu named the file. The window's property
    /// store reads back the name, the command and the id it was given, and nothing once cleared.
    #[test]
    fn window_relaunch_name_reads_back_atlas_studio() {
        let window = TestWindow::new();
        let args = vec!["--project".to_owned(), "games\\one two".to_owned()];
        let id = "AtlasEngine.GlueTest.Studio";
        assert_eq!(
            set_window_relaunch(window.0, id, "Atlas Studio", &args),
            Ok(())
        );
        let read = window_relaunch(window.0).unwrap();
        assert_eq!(read.name.as_deref(), Some("Atlas Studio"));
        assert_eq!(read.app_id.as_deref(), Some(id));
        let exe = std::env::current_exe().unwrap();
        let exe = exe.to_str().unwrap();
        assert_eq!(read.command, Some(command_line(exe, &args)));
        // A second call replaces every value.
        assert_eq!(
            set_window_relaunch(window.0, id, "Atlas Studio (dev)", &[]),
            Ok(())
        );
        let read = window_relaunch(window.0).unwrap();
        assert_eq!(read.name.as_deref(), Some("Atlas Studio (dev)"));
        assert_eq!(read.command, Some(command_line(exe, &[])));
        assert_eq!(clear_window_relaunch(window.0), Ok(()));
        assert_eq!(window_relaunch(window.0), Ok(WindowRelaunch::default()));
    }

    /// The owner's report of 2026-12-11: a debug Studio's taskbar button showed the system's
    /// blank icon. The taskbar draws a window that has its own id with the relaunch icon, and a
    /// debug executable (this test's too) holds no icon: only release builds are stamped
    /// (WID-2). An executable with no icon names none, so the taskbar keeps the window's own
    /// icon (LOGO-3).
    #[test]
    fn relaunch_icon_is_left_to_the_window_when_the_executable_has_none() {
        let exe = std::env::current_exe().unwrap();
        assert_eq!(executable_icons(&exe), 0, "a test executable holds no icon");
        let window = TestWindow::new();
        assert_eq!(
            set_window_relaunch(window.0, "AtlasEngine.GlueTest.Icon", "Atlas Hub", &[]),
            Ok(())
        );
        let read = window_relaunch(window.0).unwrap();
        assert_eq!(read.icon, None);
        assert_eq!(
            read.name.as_deref(),
            Some("Atlas Hub"),
            "the rest is written"
        );
        assert_eq!(clear_window_relaunch(window.0), Ok(()));
    }

    /// The icons a file holds are counted from the file: a system library with icons has some,
    /// a missing file none.
    #[test]
    fn executable_icons_counts_the_icons_of_a_file() {
        let root = std::env::var_os("SystemRoot").expect("Windows names its folder");
        let shell = std::path::Path::new(&root)
            .join("System32")
            .join("shell32.dll");
        assert!(executable_icons(&shell) > 0, "{}", shell.display());
        let missing = std::env::temp_dir().join(format!(
            "atlas-glue-no-such-file-{}.exe",
            std::process::id()
        ));
        assert_eq!(executable_icons(&missing), 0);
    }

    /// A window that no longer exists is refused with `NoWindow`, for every call.
    #[test]
    fn relaunch_calls_reject_a_closed_window() {
        let mut window = TestWindow::new();
        let handle = window.0;
        window.close();
        let id = "AtlasEngine.GlueTest.Closed";
        assert_eq!(
            set_window_relaunch(handle, id, "Atlas Studio", &[]),
            Err(AppIdError::NoWindow)
        );
        assert_eq!(window_relaunch(handle), Err(AppIdError::NoWindow));
        assert_eq!(clear_window_relaunch(handle), Err(AppIdError::NoWindow));
    }
}
