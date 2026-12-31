//! Native wlroots virtual pointer. No privileged input backend.
use crate::ToolError;
use std::os::fd::AsRawFd;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};
use std::time::{Duration, Instant};
use wayland_client::{
    Connection, Dispatch, QueueHandle, delegate_noop,
    globals::{GlobalListContents, registry_queue_init},
    protocol::{wl_callback, wl_output, wl_pointer, wl_registry},
};
use wayland_protocols_wlr::virtual_pointer::v1::client::{
    zwlr_virtual_pointer_manager_v1::ZwlrVirtualPointerManagerV1,
    zwlr_virtual_pointer_v1::ZwlrVirtualPointerV1,
};

struct State;
impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for State {
    fn event(
        _: &mut Self,
        _: &wl_registry::WlRegistry,
        _: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<wl_callback::WlCallback, Arc<AtomicBool>> for State {
    fn event(
        _: &mut Self,
        _: &wl_callback::WlCallback,
        event: wl_callback::Event,
        data: &Arc<AtomicBool>,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if matches!(event, wl_callback::Event::Done { .. }) {
            data.store(true, Ordering::Release);
        }
    }
}
delegate_noop!(State: ignore wl_output::WlOutput);
delegate_noop!(State: ignore ZwlrVirtualPointerManagerV1);
delegate_noop!(State: ignore ZwlrVirtualPointerV1);

pub struct Pointer {
    connection: Connection,
    pointer: ZwlrVirtualPointerV1,
    manager: ZwlrVirtualPointerManagerV1,
    queue: Mutex<wayland_client::EventQueue<State>>,
    pressed: Option<u32>,
}

fn stamp() -> Result<u32, ToolError> {
    // Wayland inputs use compositor-compatible monotonic milliseconds, not
    // milliseconds since this process/action first sent an event.
    let mut t = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    if unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut t) } != 0 {
        return Err(ToolError::new(
            "backend_failed",
            "Monotonic input clock unavailable",
        ));
    }
    Ok(((t.tv_sec as u64 * 1000) + t.tv_nsec as u64 / 1_000_000) as u32)
}

impl Pointer {
    pub fn connect() -> Result<Self, ToolError> {
        let conn = Connection::connect_to_env()
            .map_err(|_| ToolError::new("unsupported", "Wayland unavailable"))?;
        let (globals, queue) = registry_queue_init::<State>(&conn)
            .map_err(|_| ToolError::new("backend_failed", "Wayland registry discovery failed"))?;
        let outputs = globals
            .contents()
            .clone_list()
            .iter()
            .filter(|g| g.interface == "wl_output")
            .count();
        if outputs != 1 {
            return Err(ToolError::new(
                "unsupported",
                "Pointer backend requires exactly one output",
            ));
        }
        let qh = queue.handle();
        let output: wl_output::WlOutput = globals
            .bind(&qh, 1..=1, ())
            .map_err(|_| ToolError::new("unsupported", "Wayland output missing"))?;
        let manager: ZwlrVirtualPointerManagerV1 = globals
            .bind(&qh, 2..=2, ())
            .map_err(|_| ToolError::new("unsupported", "Wayland virtual pointer v2 unavailable"))?;
        let pointer = manager.create_virtual_pointer_with_output(None, Some(&output), &qh, ());
        Ok(Self {
            connection: conn,
            pointer,
            manager,
            queue: Mutex::new(queue),
            pressed: None,
        })
    }

    // The C reference performs a display roundtrip before destroying a pointer.
    // A mere flush writes bytes but does not confirm compositor processing; use a
    // deadline-bound sync callback without creating another blocking worker.
    fn sync(&self) -> Result<(), ToolError> {
        let error = || {
            ToolError::new(
                "uncertain_effect",
                "Wayland input processing acknowledgement unavailable; do not replay",
            )
        };
        let mut queue = self.queue.lock().map_err(|_| error())?;
        let ack = Arc::new(AtomicBool::new(false));
        let _callback = self.connection.display().sync(&queue.handle(), ack.clone());
        self.connection.flush().map_err(|_| error())?;
        let until = Instant::now() + Duration::from_millis(250);
        loop {
            queue.dispatch_pending(&mut State).map_err(|_| error())?;
            if ack.load(Ordering::Acquire) {
                return Ok(());
            }
            let remaining = until.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return Err(error());
            }
            let Some(guard) = queue.prepare_read() else {
                continue;
            };
            let mut fd = libc::pollfd {
                fd: guard.connection_fd().as_raw_fd(),
                events: libc::POLLIN,
                revents: 0,
            };
            let result = unsafe { libc::poll(&mut fd, 1, remaining.as_millis().max(1) as i32) };
            if result != 1 || fd.revents & libc::POLLIN == 0 {
                return Err(error());
            }
            guard.read().map_err(|_| error())?;
        }
    }

    pub fn move_to(&self, x: u32, y: u32, width: u32, height: u32) -> Result<(), ToolError> {
        self.pointer.motion_absolute(stamp()?, x, y, width, height);
        self.pointer.frame();
        self.sync()
    }

    pub fn press(&mut self, button: u32) -> Result<(), ToolError> {
        let now = stamp()?;
        self.pressed = Some(button);
        self.pointer
            .button(now, button, wl_pointer::ButtonState::Pressed);
        self.pointer.frame();
        self.sync()
    }

    pub fn release(&mut self) -> Result<(), ToolError> {
        if let Some(button) = self.pressed {
            self.pointer.button(
                stamp().map_err(|_| {
                    ToolError::new("uncertain_effect", "Button release clock unavailable")
                })?,
                button,
                wl_pointer::ButtonState::Released,
            );
            self.pointer.frame();
            self.sync()?;
            self.pressed = None;
        }
        Ok(())
    }

    pub fn scroll(&self, horizontal: bool, amount: i32) -> Result<(), ToolError> {
        let axis = if horizontal {
            wl_pointer::Axis::HorizontalScroll
        } else {
            wl_pointer::Axis::VerticalScroll
        };
        self.pointer.axis_source(wl_pointer::AxisSource::Wheel);
        self.pointer
            .axis_discrete(stamp()?, axis, f64::from(amount) * 15.0, amount);
        self.pointer.frame();
        self.sync()
    }
}

impl Drop for Pointer {
    fn drop(&mut self) {
        let _ = self.release();
        self.pointer.destroy();
        self.manager.destroy();
        let _ = self.sync();
    }
}
