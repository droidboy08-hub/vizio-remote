//! The cursor the remote drives.
//!
//! It is a Wayland virtual mouse, so the desktop treats it like a real
//! pointer: the arrow shows up, and a click lands on whatever is under it.

use std::os::fd::AsRawFd;
use std::sync::OnceLock;
use std::time::Instant;

use wayland_client::globals::{registry_queue_init, GlobalListContents};
use wayland_client::protocol::{wl_pointer, wl_registry};
use wayland_client::{Connection, Dispatch, EventQueue, QueueHandle};
use wayland_protocols_wlr::virtual_pointer::v1::client::{
    zwlr_virtual_pointer_manager_v1::ZwlrVirtualPointerManagerV1,
    zwlr_virtual_pointer_v1::ZwlrVirtualPointerV1,
};

/// How far one press of a direction button moves the cursor, in screen pixels.
/// Holding the button repeats, and the step grows so a long hold can cross the screen.
pub fn step_pixels(repeats: u16) -> i32 {
    match repeats {
        0 => 28,
        1..=3 => 42,
        4..=10 => 70,
        _ => 108,
    }
}

pub struct Pointer {
    queue: EventQueue<State>,
    pointer: ZwlrVirtualPointerV1,
}

struct State;

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for State {
    fn event(
        _state: &mut State,
        _proxy: &wl_registry::WlRegistry,
        _event: wl_registry::Event,
        _data: &GlobalListContents,
        _conn: &Connection,
        _qh: &QueueHandle<State>,
    ) {
    }
}

wayland_client::delegate_noop!(State: ZwlrVirtualPointerV1);
wayland_client::delegate_noop!(State: ZwlrVirtualPointerManagerV1);

impl Pointer {
    pub fn connect() -> Result<Self, String> {
        let conn = Connection::connect_to_env().map_err(|err| {
            format!("Could not open the Wayland display, so the cursor cannot move. {err}")
        })?;
        let (globals, mut queue) = registry_queue_init::<State>(&conn)
            .map_err(|err| format!("Could not talk to the desktop to create a cursor. {err}"))?;
        let manager: ZwlrVirtualPointerManagerV1 =
            globals.bind(&queue.handle(), 1..=2, ()).map_err(|_| {
                "This desktop does not allow a program to create a mouse cursor.".to_string()
            })?;
        let pointer = manager.create_virtual_pointer(None, &queue.handle(), ());
        queue
            .roundtrip(&mut State)
            .map_err(|err| format!("Could not create the cursor. {err}"))?;
        Ok(Self { queue, pointer })
    }

    pub fn move_by(&mut self, dx: i32, dy: i32) -> Result<(), String> {
        if dx == 0 && dy == 0 {
            return Ok(());
        }
        self.pointer.motion(time_ms(), dx as f64, dy as f64);
        self.pointer.frame();
        self.finish()
    }

    pub fn button(&mut self, code: u32, pressed: bool) -> Result<(), String> {
        let state = if pressed {
            wl_pointer::ButtonState::Pressed
        } else {
            wl_pointer::ButtonState::Released
        };
        self.pointer.button(time_ms(), code, state);
        self.pointer.frame();
        self.finish()
    }

    /// Read anything the desktop sent back, then send our requests.
    fn finish(&mut self) -> Result<(), String> {
        self.drain();
        self.queue
            .flush()
            .map_err(|err| format!("Could not move the cursor. {err}"))
    }

    pub fn drain(&mut self) {
        for _ in 0..2 {
            let Some(guard) = self.queue.prepare_read() else {
                if self.queue.dispatch_pending(&mut State).unwrap_or(0) == 0 {
                    return;
                }
                continue;
            };
            let mut poll_fd = libc::pollfd {
                fd: guard.connection_fd().as_raw_fd(),
                events: libc::POLLIN,
                revents: 0,
            };
            let ready = unsafe { libc::poll(&mut poll_fd, 1, 0) };
            if ready > 0 {
                let _ = guard.read();
                let _ = self.queue.dispatch_pending(&mut State);
            }
            return;
        }
    }
}

fn time_ms() -> u32 {
    static START: OnceLock<Instant> = OnceLock::new();
    let start = START.get_or_init(Instant::now);
    start.elapsed().as_millis() as u32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steps_speed_up_while_a_button_is_held() {
        assert!(step_pixels(0) < step_pixels(2));
        assert!(step_pixels(2) < step_pixels(8));
        assert!(step_pixels(8) < step_pixels(20));
    }
}
