//! `rust-toast`: native notification cards, a port of go-toast v0.2.0
//! (github.com/StephenSHorton/go-toast). It grew up inside Irori and is
//! shared by suzuri and other apps.
//!
//! Cards stack in a corner of the active screen, over every other window,
//! never take focus, and carry up to two buttons and the s&box editor
//! sounds. They are custom-drawn windows, not OS notification-center
//! toasts: on Windows layered, topmost, `WS_EX_NOACTIVATE` tool windows on
//! one dedicated UI thread with its own message loop ([`win32`]); on macOS
//! non-activating `NSPanel`s on the AppKit main thread Tauri already runs
//! (`darwin.rs`, compiled and checked on the Mac). Elsewhere every call
//! is a no-op.
//!
//! Set the look once with [`configure`] (start from [`Config::default`]),
//! apply the person's settings with [`set_options`], then [`post`].
//!
//! The stack is a list with a deck in the corner ([`Motion`]): oldest at
//! the corner, newest farthest out, older cards folded into a deck at rest;
//! hovering opens it (the wheel moves through a stack too tall for the
//! screen), a sideways drag throws a card away, and every change animates
//! unless the OS asks for reduced motion.
//!
//! The model ([`note`], [`layout`], [`config`], [`sound`]) and the window
//! sync ([`engine`]) are OS-agnostic, so tests drive the engine headless
//! with a recording [`engine::Surface`].
//!
//! Not ported: `IgnoreInput`, `HoldClickThrough` and `Main` (Toru's auto
//! clicker and plain-Go programs).
//!
//! Wiring: on Windows nothing is needed; the first post starts
//! the card thread. On macOS the AppKit side queues all its work on the
//! main dispatch queue, which runs because Tauri runs NSApp on the main
//! thread; never start a second NSApp loop.

pub mod confetti;
pub mod config;
pub mod engine;
pub mod layout;
pub mod note;
#[cfg(feature = "cli")]
pub mod protocol;
pub mod share;
pub mod sound;

#[cfg(windows)]
pub mod win32;

#[cfg(target_os = "macos")]
mod darwin;

use std::sync::LazyLock;

pub use config::{
    Accents, CardAccent, Color, Config, DARK, Kind, LIGHT, Motion, Palette, Scheme, hex, rgb,
};
pub use engine::{
    Area, CLEAR_KEY, Clear, Engine, Glide, Look, Measured, Mouse, Painter, Surface, Wheel,
};
pub use note::{
    Action, CORNER_BOTTOM_LEFT, CORNER_BOTTOM_RIGHT, CORNER_TOP_LEFT, CORNER_TOP_RIGHT, Callback,
    Data, Image, Note, Options,
};

/// The process's cards.
pub(crate) static ENGINE: LazyLock<Engine> = LazyLock::new(Engine::new);

/// The process's way into the shared stack ([`share`]).
static SHARE: LazyLock<share::Share> = LazyLock::new(|| {
    share::Share::new(
        &ENGINE,
        if platform::DRAWS {
            share::default_dir()
        } else {
            None
        },
        platform::wake,
        platform::play,
    )
});

#[cfg(windows)]
use win32 as platform;

#[cfg(target_os = "macos")]
use darwin as platform;

#[cfg(not(any(windows, target_os = "macos")))]
mod platform {
    pub fn wake() {}
    pub fn wake_if_started() {}
    pub fn play(_: std::sync::Arc<[u8]>) {}
    pub const DRAWS: bool = false;
}

/// Sets the app-level setup: the look (palettes, scheme, corners, glass)
/// and capture. Call it at startup, before the first post (the window
/// classes and title are fixed when the first card opens), and again
/// whenever the look changes: the cards on screen restyle at once.
pub fn configure(c: Config) {
    if SHARE.configure(c) && platform::DRAWS {
        platform::wake_if_started();
    }
}

/// The setup in effect, with defaults filled in.
pub fn current_config() -> Config {
    ENGINE.config()
}

/// Applies the person's settings. Turning cards off clears them.
pub fn set_options(o: Options) {
    if SHARE.set_options(o) && platform::DRAWS {
        platform::wake_if_started();
    }
}

/// The settings in effect.
pub fn current_options() -> Options {
    ENGINE.options()
}

/// Shows n (or replaces the card with its id) and plays its sound. A no-op
/// when cards are off, and on a platform without cards. Never blocks.
pub fn post(n: Note) {
    if platform::DRAWS {
        SHARE.post(n);
    }
}

/// Gives the card with n's id new content, if it is up: no sound, and its
/// time goes on where a [`post`] would start it again.
pub fn update(n: Note) {
    if platform::DRAWS {
        SHARE.update(n);
    }
}

/// Puts the stack in this rectangle instead of the active screen's work
/// area, or takes it off the screen for a while ([`Area`]). The cards on
/// screen follow.
pub fn set_area(a: Area) {
    if ENGINE.set_area(a) && platform::DRAWS {
        platform::wake_if_started();
    }
}

/// Lets the program draw its cards itself ([`Painter`]). `make` runs once
/// on the card thread, when the first card opens, so call this before the
/// first [`post`]; when it returns `None` the library draws after all.
/// Windows only for now: false, and nothing changes, elsewhere.
pub fn set_painter(make: impl FnOnce() -> Option<Box<dyn Painter>> + Send + 'static) -> bool {
    #[cfg(windows)]
    win32::set_painter(Box::new(make));
    #[cfg(not(windows))]
    drop(make);
    cfg!(windows)
}

/// Measures, draws and places the cards on screen again, for a [`Painter`]
/// whose own look changed or that lost what it had drawn.
pub fn refresh() {
    ENGINE.refresh();
    if platform::DRAWS {
        platform::wake_if_started();
    }
}

/// Removes the card with id, if it is up, without running its callbacks.
pub fn close(id: &str) {
    if platform::DRAWS {
        SHARE.close(id);
    }
}

/// Dismisses every card this program posted, sticky ones too, as if each
/// one's x were pressed: each slides out and its `on_dismiss` runs (on its
/// own thread). Other programs' cards in a shared stack ([`share`]) stay;
/// the "Clear all" button on the open stack ([`Config::clear_all`]) takes
/// them all.
pub fn dismiss_all() {
    if platform::DRAWS {
        SHARE.dismiss_all();
    }
}

/// Posts a plain card: ok picks Success or Error.
pub fn show(title: &str, body: &str, ok: bool) {
    post(Note {
        title: title.into(),
        body: body.into(),
        kind: if ok { Kind::Success } else { Kind::Error },
        ..Note::default()
    });
}

/// Plays kind's sound without a card. It honours the volume but not
/// `enabled` or `sound`.
pub fn play_sound(kind: Kind) {
    if let Some(b) = sound::sound_bytes(sound::sound_for(kind, false), current_options().volume) {
        platform::play(b);
    }
}

/// The ids of this program's cards that are still up, oldest first: how a
/// program learns that one ran out or was pushed off a full stack, for
/// which no callback runs. A [`Painter`] hears [`Painter::remove`] once the
/// card is no longer among them. Cards without an id are left out.
pub fn live() -> Vec<String> {
    SHARE.live()
}

/// Whether any card is on screen.
pub fn visible() -> bool {
    SHARE.visible()
}

/// Keeps a test program alive for d with the cards working: on macOS it
/// runs NSApp on the main thread meanwhile (a program without Tauri has no
/// AppKit loop, and cards need one); elsewhere it sleeps. The app never
/// calls it.
pub fn run_for(d: std::time::Duration) {
    #[cfg(target_os = "macos")]
    darwin::run_for(d);
    #[cfg(not(target_os = "macos"))]
    std::thread::sleep(d);
}

/// The cards on screen, oldest first (smoke tests).
pub fn card_keys() -> Vec<u64> {
    ENGINE.keys()
}
