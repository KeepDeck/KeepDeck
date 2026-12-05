//! Where SF Mono's faces are on macOS.

use std::path::Path;

use crate::infrastructure::paint::Face;

/// Terminal.app's folder of SF Mono's static faces. fontdb does not scan it,
/// so the painter loads the faces by path.
const FONTS: &str = "/System/Applications/Utilities/Terminal.app/Contents/Resources/Fonts";

/// SF Mono as the terminal draws it: the static faces shipped in Terminal.app
/// — regular and bold, upright and italic. The system's own `.SF NS Mono` is a
/// variable face whose default instance is weight 295, and cosmic-text selects
/// no variation instance.
///
/// The face of a pane the painter draws is decided here, and only here: it
/// is one for the whole process, and it is SF Mono or nothing (a missing face
/// is refused, never replaced by Menlo). The page's `TERMINAL_FONT_FAMILY`
/// (`packages/terminal-kit`) is the face of the panes xterm.js still draws,
/// and goes with it; unlike the colours and the text size, the page does not
/// hand this face over.
pub fn sf_mono() -> Face {
    Face {
        family: "SF Mono".to_string(),
        files: [
            "SF-Mono-Regular.otf",
            "SF-Mono-Bold.otf",
            "SF-Mono-RegularItalic.otf",
            "SF-Mono-BoldItalic.otf",
        ]
        .into_iter()
        .map(|file| Path::new(FONTS).join(file))
        .collect(),
    }
}
