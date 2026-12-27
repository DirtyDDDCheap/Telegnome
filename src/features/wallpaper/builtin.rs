//! The app's own wallpaper. The gradient and the pattern are CSS on the message list's overlay
//! (`history.css`): GTK loads `data/pattern.svg` from the gresource once and tiles the
//! texture, so resizes and scrolling only move a cached texture. The Settings
//! switches hide the image through `css`; the plain chat colour stays.

/// Hides the wallpaper image, the overlay keeps the plain chat colour.
const HIDDEN: &str = ".chat-wallpaper { background-image: none; }";

/// The pattern alone: the gradient would light up a black screen.
const ON_BLACK: &str = "window.dark .chat-wallpaper {
  background-image: url(\"resource:///dev/ggram/Ggram/wallpaper/pattern-dark.svg\");
}";

/// Without bubbles the messages lie on the plain page, and the chips on it need their
/// own color.
const LIST: &str = ".chat-wallpaper { background-image: none; background-color: var(--view-bg); }
.day-separator { background-color: var(--badge-muted-bg); color: var(--fg); }
.reaction-pill:not(.chosen) { background-color: var(--hover); }";

/// Extra CSS for the wallpaper and bubble switches, appended to the accent override.
pub fn css(is_enabled: bool, has_bubbles: bool, is_black: bool) -> &'static str {
    match (has_bubbles, is_enabled) {
        (false, _) => LIST,
        (true, false) => HIDDEN,
        (true, true) if is_black => ON_BLACK,
        (true, true) => "",
    }
}
