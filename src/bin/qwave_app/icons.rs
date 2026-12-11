// Embedded, monochrome paths in a shared 24 × 24 view box. No font or bundle assets.
macro_rules! icons {
    ($($icon:ident: ($name:literal, $key:literal, $path:literal)),+ $(,)?) => {
        #[derive(Clone, Copy)]
        pub(super) enum Icon { $($icon),+ }
        impl Icon {
            pub(super) fn details(self) -> (&'static str, &'static str, &'static [u8]) {
                match self { $(Self::$icon => ($name, $key, concat!(
                    r#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24"><path fill="none" stroke="black" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" d=""#,
                    $path, r#""/></svg>"#
                ).as_bytes())),+ }
            }
        }
    };
}

icons! {
    Import: ("Import Audio", "⌘I", "M3 8V5h7l2 3h9v12H3Z M9 14h6 M12 11v6"),
    Save: ("Save Project", "⌘S", "M4 3h12l4 4v14H4z M8 3v6h7V3 M8 21v-8h8v8"),
    Focus: ("Zoom to Selection","⌘2","M3 4v16 M21 4v16 M7 12h10 M10 9l-3 3 3 3 M14 9l3 3-3 3"),
    Start: ("Return to Start","Return","M5 5v14 M19 5 9 12l10 7z"),
    FadeIn: ("Fade In","","M3 19H21V5 M3 19Q15 19 21 5"),
    FadeOut: ("Fade Out","","M21 19H3V5 M21 19Q9 19 3 5"),
    Normalize: ("Normalize to −1 dBFS","","M3 4h18 M3 20h18 M4 11v2 M8 9v6 M12 7v10 M16 9v6 M20 11v2"),
    Undo: ("Undo", "⌘Z", "M9 4 4 9l5 5 M4 9h9a7 7 0 0 1 7 7v3"),
    Redo: ("Redo", "⇧⌘Z", "M15 4l5 5-5 5 M20 9h-9a7 7 0 0 0-7 7v3"),
    Cut: ("Cut", "⌘X", "M9 15 20 3 M9 9l11 12 M6 4a3 3 0 1 0 .1 0z M6 14a3 3 0 1 0 .1 0z"),
    Copy: ("Copy", "⌘C", "M8 8h12v13H8z M5 16H3V3h12v2"),
    Paste: ("Paste", "⌘V", "M8 5H5v16h14V5h-3 M9 3h6v4H9z"),
    Delete: ("Delete", "Delete", "M3 6h18 M9 6V3h6v3 M6 6l1 15h10l1-15 M10 10v7 M14 10v7"),
    Trim: ("Keep Selection", "⌘T", "M7 3v14h14 M3 7h14v14"),
    Silence: ("Silence Selection", "", "M3 10h4l5-5v14l-5-5H3z M16 9l5 6 M21 9l-5 6"),
    AllLanes: ("Select All Lanes", "⇧⌘A", "M3 5l1 1 2-3 M9 5h12 M3 12l1 1 2-3 M9 12h12 M3 19l1 1 2-3 M9 19h12"),
    AllTime: ("Select All Time", "⌘A", "M3 4v16 M21 4v16 M6 12h12 M9 9l-3 3 3 3 M15 9l3 3-3 3"),
    ZoomOut: ("Zoom Out", "", "M10 3a7 7 0 1 0 .1 0z M15 15l6 6 M7 10h6"),
    ZoomIn: ("Zoom In", "", "M10 3a7 7 0 1 0 .1 0z M15 15l6 6 M7 10h6 M10 7v6"),
    Fit: ("Fit Timeline", "⌘0", "M4 8V4h5 M15 4h5v4 M20 16v4h-5 M9 20H4v-4"),
    Loop: ("Loop Playback", "⌘L", "M16 3l4 4-4 4 M20 7H8a5 5 0 0 0-5 5 M8 21l-4-4 4-4 M4 17h12a5 5 0 0 0 5-5"),
    Play: ("Play", "Space", "M6 3l14 9-14 9z"),
    PlaySelection: ("Play Selection", "Space", "M7 5l11 7-11 7z M21 5v14"),
    Stop: ("Stop", "Space", "M5 5h14v14H5z"),
    SpeakerMuted: ("Mute Lane", "", "M3 9v6h4l5 5V4L7 9z M16 9l5 6 M21 9l-5 6"),
    SoloSquare: ("Solo Lane", "", "M5 5h14v14H5z"),
    Minimize: ("Minimize Lane", "", "M6 7l6 6 6-6 M4 18h16"),
    Restore: ("Restore Lane", "", "M6 13l6-6 6 6 M4 18h16"),
    Split: ("Split Stereo Track", "", "M4 12h16 M12 9V2 M8 6l4-4 4 4 M12 15v7 M8 18l4 4 4-4"),
    Remove: ("Remove Lane", "", "M6 6l12 12 M18 6 6 18"),
}
