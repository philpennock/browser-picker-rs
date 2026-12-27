//! Telling a screen reader what's in the window, which FLTK doesn't do.
//! AccessKit speaks its protocol, AT-SPI, over D-Bus; `State::aloud` says
//! what there is. Without a screen reader running, none of it is started.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::Duration;

use accesskit::{ActionHandler, ActionRequest, ActivationHandler, DeactivationHandler, TreeUpdate};
use accesskit_unix::Adapter;
use fltk::app;
use fltk::enums::Event;

use super::state::State;
use crate::trace;

/// Sent to the window when a screen reader wants something done.
pub const ASKED: Event = Event::from_i32(1000);

/// How long to wait to hear whether one is running, at the point where the
/// window is ready to show.
const ANSWER_WAIT: Duration = Duration::from_millis(20);
/// How long it may take to connect to one, with the window already up.
const CONNECT_WAIT: Duration = Duration::from_millis(500);

/// Asks whether a screen reader is running, on a thread of its own.
pub fn ask() -> Receiver<bool> {
    let (tx, rx) = mpsc::channel();
    // For the trial, to time it switched off.
    if std::env::var_os("BROWSER_PICKER_SCREEN_READER").is_some_and(|v| v == "off") {
        return rx;
    }
    if let Some(bus) = crate::dbus::connect_session() {
        let _ = std::thread::Builder::new().spawn(move || {
            let _ = tx.send(crate::dbus::screen_reader_on(bus, Duration::from_millis(250)));
        });
    }
    rx
}

/// The answer to `ask`: no, if none comes in time.
pub fn answer(rx: &Receiver<bool>) -> bool {
    rx.recv_timeout(ANSWER_WAIT).unwrap_or(false)
}

struct Tree(Option<TreeUpdate>, Sender<()>);

impl ActivationHandler for Tree {
    fn request_initial_tree(&mut self) -> Option<TreeUpdate> {
        let tree = self.0.take();
        let _ = self.1.send(());
        tree
    }
}

struct Asks(Sender<ActionRequest>);

impl ActionHandler for Asks {
    fn do_action(&mut self, request: ActionRequest) {
        if self.0.send(request).is_ok() {
            app::awake();
        }
    }
}

struct Gone;

impl DeactivationHandler for Gone {
    fn deactivate_accessibility(&mut self) {}
}

pub struct Aloud {
    adapter: Adapter,
    title: &'static str,
    asks: Receiver<ActionRequest>,
    active: Receiver<()>,
}

/// Starts telling a screen reader, if there is one.
pub fn start(on: bool, state: &Rc<RefCell<State>>, title: &'static str) -> Option<Aloud> {
    if !on {
        return None;
    }
    let (tx, active) = mpsc::channel();
    let (ask, asks) = mpsc::channel();
    let tree = Tree(Some(state.borrow().aloud(title)), tx);
    let adapter = Adapter::new(tree, Asks(ask), Gone);
    trace::mark("telling a screen reader");
    Some(Aloud {
        adapter,
        title,
        asks,
        active,
    })
}

impl Aloud {
    /// Waits until it's connected, so that nothing is opened later.
    pub fn wait(&mut self) {
        let _ = self.active.recv_timeout(CONNECT_WAIT);
    }

    /// Passes on what has changed, and does what's asked.
    pub fn keep_up(
        &mut self,
        state: &Rc<RefCell<State>>,
        focused: bool,
        asked: &Rc<Cell<Option<ActionRequest>>>,
    ) {
        while let Ok(r) = self.asks.try_recv() {
            asked.set(Some(r));
            let _ = app::handle_main(ASKED);
        }
        self.adapter.update_if_active(|| state.borrow().aloud(self.title));
        self.adapter.update_window_focus_state(focused);
    }
}
