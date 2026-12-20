//! The icon set: thin line icons drawn on a 16 by 16 grid.
//!
//! Every icon is one SVG path (`d` attribute) meant to be stroked, never filled, with a 1.5 px
//! stroke, round caps and round joins (see [`crate::tokens::IconSize::stroke_tenths`]). Absolute
//! coordinates stay in the safe area of 1.5 to 14.5 so the stroke is never clipped by the box.
//! The set is drawn in-house (decision UI-1): there is no third-party licence to read. It covers
//! the vocabulary of the ten-window minimum editor; new icons are added when a panel needs them.

macro_rules! icons {
    ($($variant:ident = $name:literal, $path:literal;)+) => {
        /// An icon of the set.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
        pub enum Icon {
            $(#[doc = concat!("`", $name, "`")] $variant,)+
        }

        impl Icon {
            /// Every icon in catalogue order.
            pub const ALL: [Self; icons!(@count $($variant)+)] = [$(Self::$variant,)+];

            /// Stable name used in documents and the gallery.
            #[must_use]
            pub const fn name(self) -> &'static str {
                match self { $(Self::$variant => $name,)+ }
            }

            /// The icon with this name.
            #[must_use]
            pub fn from_name(name: &str) -> Option<Self> {
                match name { $($name => Some(Self::$variant),)+ _ => None }
            }

            /// The SVG path data on the 16 px grid (stroke only).
            #[must_use]
            pub const fn path(self) -> &'static str {
                match self { $(Self::$variant => $path,)+ }
            }
        }
    };
    (@count) => { 0 };
    (@count $head:ident $($tail:ident)*) => { 1 + icons!(@count $($tail)*) };
}

icons! {
    ChevronRight = "chevron_right", "M6 3.5L10.5 8L6 12.5";
    ChevronDown = "chevron_down", "M3.5 6L8 10.5L12.5 6";
    ArrowLeft = "arrow_left", "M13 8H3M7.5 3.5L3 8L7.5 12.5";
    ArrowRight = "arrow_right", "M3 8H13M8.5 3.5L13 8L8.5 12.5";
    Search = "search", "M11.5 7A4.5 4.5 0 1 1 2.5 7A4.5 4.5 0 1 1 11.5 7ZM10.5 10.5L13.5 13.5";
    Plus = "plus", "M8 3V13M3 8H13";
    Close = "close", "M4 4L12 12M12 4L4 12";
    More = "more", "M3.5 8H3.51M8 8H8.01M12.5 8H12.51";
    Check = "check", "M3 8.5L6.5 12L13 4.5";
    Clock = "clock", "M13.5 8A5.5 5.5 0 1 1 2.5 8A5.5 5.5 0 1 1 13.5 8ZM8 5V8L10 9.5";
    Folder = "folder", "M2 4.5C2 3.9 2.4 3.5 3 3.5H6L7.5 5H13C13.6 5 14 5.4 14 6V11.5C14 12.1 13.6 12.5 13 12.5H3C2.4 12.5 2 12.1 2 11.5Z";
    File = "file", "M4.5 2.5H9L12 5.5V13.5H4.5ZM9 2.5V5.5H12";
    Settings = "settings", "M2.5 5H5M8.5 5H13.5M8.5 5A1.75 1.75 0 1 1 5 5A1.75 1.75 0 1 1 8.5 5ZM2.5 11H9M12.5 11H13.5M12.5 11A1.75 1.75 0 1 1 9 11A1.75 1.75 0 1 1 12.5 11Z";
    Entity = "entity", "M8 2L13.5 5V11L8 14L2.5 11V5ZM2.5 5L8 8L13.5 5M8 8V14";
    Hierarchy = "hierarchy", "M3 3H6.5V6H3ZM8.5 10H13V13H8.5ZM4.75 6V11.5H8.5";
    Eye = "eye", "M1.5 8C3 5 5.3 3.5 8 3.5C10.7 3.5 13 5 14.5 8C13 11 10.7 12.5 8 12.5C5.3 12.5 3 11 1.5 8ZM9.75 8A1.75 1.75 0 1 1 6.25 8A1.75 1.75 0 1 1 9.75 8Z";
    EyeOff = "eye_off", "M1.5 8C3 5 5.3 3.5 8 3.5C10.7 3.5 13 5 14.5 8C13 11 10.7 12.5 8 12.5C5.3 12.5 3 11 1.5 8ZM3 3L13 13";
    Lock = "lock", "M4 7.5H12V13H4ZM5.5 7.5V5.5A2.5 2.5 0 0 1 10.5 5.5V7.5";
    Unlock = "unlock", "M4 7.5H12V13H4ZM5.5 7.5V5.5A2.5 2.5 0 0 1 10.3 4.5";
    Move = "move", "M8 2V14M2 8H14M6 4L8 2L10 4M6 12L8 14L10 12M4 6L2 8L4 10M12 6L14 8L12 10";
    Rotate = "rotate", "M13 8A5 5 0 1 1 11.5 4.5M12 2V5H9";
    Scale = "scale", "M3 13V9M3 13H7M3 13L7.5 8.5M13 3V7M13 3H9M13 3L8.5 7.5";
    Select = "select", "M3.5 2.5L12.5 7L8 8.5L6.5 13Z";
    Grid = "grid", "M2.5 2.5H13.5V13.5H2.5ZM2.5 8H13.5M8 2.5V13.5";
    Camera = "camera", "M2 5.5H4.5L5.5 4H10.5L11.5 5.5H14V12.5H2ZM10.25 8.75A2.25 2.25 0 1 1 5.75 8.75A2.25 2.25 0 1 1 10.25 8.75Z";
    Reset = "reset", "M3 6H9.5A3.5 3.5 0 0 1 9.5 13H6M5.5 3.5L3 6L5.5 8.5";
    Link = "link", "M6.5 9.5L9.5 6.5M7 4.5L8 3.5A2.5 2.5 0 0 1 11.5 7L10.5 8M9 11.5L8 12.5A2.5 2.5 0 0 1 4.5 9L5.5 8";
    Image = "image", "M2.5 3.5H13.5V12.5H2.5ZM2.5 11L6 7.5L9 10.5L10.5 9L13.5 12M10.5 6H10.51";
    Mesh = "mesh", "M8 2.5L13.5 12.5H2.5ZM8 2.5V12.5";
    Audio = "audio", "M3 6.5H5.5L9 3.5V12.5L5.5 9.5H3ZM11.5 6A3 3 0 0 1 11.5 10";
    Script = "script", "M5.5 4.5L2 8L5.5 11.5M10.5 4.5L14 8L10.5 11.5M9 3L7 13";
    Material = "material", "M13.5 8A5.5 5.5 0 1 1 2.5 8A5.5 5.5 0 1 1 13.5 8ZM2.8 7C6 7.5 10 6.5 13 5";
    List = "list", "M5.5 4H13.5M5.5 8H13.5M5.5 12H13.5M2.5 4H2.51M2.5 8H2.51M2.5 12H2.51";
    Play = "play", "M5 3L12.5 8L5 13Z";
    Pause = "pause", "M5.5 3.5V12.5M10.5 3.5V12.5";
    Stop = "stop", "M4 4H12V12H4Z";
    Step = "step", "M4 3L10 8L4 13ZM12 3V13";
    Terminal = "terminal", "M2.5 3.5H13.5V12.5H2.5ZM5 6.5L7 8L5 9.5M8.5 10H11";
    Info = "info", "M13.5 8A5.5 5.5 0 1 1 2.5 8A5.5 5.5 0 1 1 13.5 8ZM8 7.5V11M8 5H8.01";
    Warning = "warning", "M8 2.5L14 13H2ZM8 6.5V9.5M8 11.5H8.01";
    Error = "error", "M13.5 8A5.5 5.5 0 1 1 2.5 8A5.5 5.5 0 1 1 13.5 8ZM5.5 5.5L10.5 10.5M10.5 5.5L5.5 10.5";
    Filter = "filter", "M2.5 3.5H13.5L9.5 8.5V13L6.5 11.5V8.5Z";
    Trash = "trash", "M3 4.5H13M6 4.5V3H10V4.5M4.5 4.5L5 13H11L11.5 4.5M7 7V11M9 7V11";
    Export = "export", "M8 10V2.5M5 5.5L8 2.5L11 5.5M3 9V13.5H13V9";
    Command = "command", "M5.5 5.5V3.75A1.75 1.75 0 1 0 3.75 5.5H12.25A1.75 1.75 0 1 0 10.5 3.75V12.25A1.75 1.75 0 1 0 12.25 10.5H3.75A1.75 1.75 0 1 0 5.5 12.25ZM5.5 5.5H10.5V10.5H5.5Z";
    Tasks = "tasks", "M2.5 4.5L3.5 5.5L5 3.5M7.5 4.5H13.5M2.5 11.5L3.5 12.5L5 10.5M7.5 11.5H13.5";
    Bell = "bell", "M4 11V7A4 4 0 0 1 12 7V11L13 12.5H3ZM6.5 14H9.5";
    Spinner = "spinner", "M8 2.5A5.5 5.5 0 1 0 13.5 8";
    Sidebar = "sidebar", "M2.5 3H13.5V13H2.5ZM6 3V13";
    Save = "save", "M3 3H11L13 5V13H3ZM5.5 3V6H10V3M5.5 13V9.5H10.5V13";
    Edit = "edit", "M3 13L3.5 10L10.5 3L13 5.5L6 12.5ZM9 4.5L11.5 7";
    Duplicate = "duplicate", "M5.5 5.5H13V13H5.5ZM3 10.5V3H10.5";
}
