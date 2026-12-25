//! See-through mode: the whole window faded and on top of the other programs, to paint over what one
//! of them shows. The pointer goes to the painting or, through the window, to the program behind.
//!
//! The window system does the fading, so the painting and how it is drawn know nothing of it.

use std::sync::Arc;

use winit::window::{Window, WindowLevel};

/// How faint and how solid the window can be made. Never quite gone, or nobody would find it.
pub const OPACITY: std::ops::RangeInclusive<f32> = 0.1..=1.0;

/// Who gets the pointer while the window is see-through.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reach {
    Painting,
    Behind,
}

/// What was last asked of the window system.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Look {
    on_top: bool,
    through: bool,
    /// 0..=255, or `None` for a window that was never faded.
    alpha: Option<u8>,
}

#[derive(Default)]
pub struct Glass {
    /// `None` without a screen, as in the tests.
    window: Option<Arc<Window>>,
    system: Option<native::System>,
    reach: Option<Reach>,
    look: Look,
}

impl Glass {
    pub fn new(window: Option<Arc<Window>>) -> Self {
        Self { window, ..Self::default() }
    }

    /// Who gets the pointer, or `None` while the window is a normal one.
    pub fn reach(&self) -> Option<Reach> {
        self.reach
    }

    /// Change the mode, or say why this desktop cannot do it. [`Self::hold`] makes it so.
    pub fn set(&mut self, to: Option<Reach>) -> Result<(), String> {
        if to.is_some()
            && self.reach.is_none()
            && let Some(w) = &self.window
        {
            self.system = Some(native::System::new(w)?);
        }
        self.reach = to;
        Ok(())
    }

    /// Make the window look and behave as the mode asks, every frame.
    pub fn hold(&mut self, opacity: f32) {
        let (Some(w), Some(system)) = (&self.window, &self.system) else { return };
        let opacity = opacity.clamp(*OPACITY.start(), *OPACITY.end());
        let want = Look {
            on_top: self.reach.is_some(),
            through: self.reach == Some(Reach::Behind),
            alpha: self.reach.map(|_| (opacity * 255.0).round() as u8),
        };
        if want.on_top != self.look.on_top {
            w.set_window_level(if want.on_top { WindowLevel::AlwaysOnTop } else { WindowLevel::Normal });
        }
        if want.through != self.look.through {
            system.let_through(w, want.through);
        }
        // Windows forgets the fading whenever winit changes something else about the window.
        if want.alpha != self.look.alpha || (cfg!(windows) && want.alpha.is_some()) {
            system.fade(w, want.alpha);
        }
        self.look = want;
    }

    /// Stop being on top until the next [`Self::hold`], so that a file dialog is not opened under
    /// the window that waits for it.
    pub fn step_down(&mut self) {
        if let Some(w) = self.window.as_ref().filter(|_| self.look.on_top) {
            w.set_window_level(WindowLevel::Normal);
            self.look.on_top = false;
        }
    }
}

#[cfg(windows)]
mod native {
    use windows_sys::Win32::Foundation::HWND;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GWL_EXSTYLE, GetLayeredWindowAttributes, GetWindowLongPtrW, LWA_ALPHA, SetLayeredWindowAttributes, SetWindowLongPtrW, WS_EX_LAYERED,
    };
    use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use winit::window::Window;

    pub struct System(HWND);

    impl System {
        pub fn new(w: &Window) -> Result<Self, String> {
            match w.window_handle().map(|h| h.as_raw()) {
                Ok(RawWindowHandle::Win32(h)) => Ok(Self(h.hwnd.get() as HWND)),
                _ => Err("This window cannot be made see-through".into()),
            }
        }

        pub fn let_through(&self, w: &Window, on: bool) {
            if let Err(e) = w.set_cursor_hittest(!on) {
                log::warn!("see-through: {e}");
            }
        }

        pub fn fade(&self, _: &Window, alpha: Option<u8>) {
            let layered = WS_EX_LAYERED as isize;
            // SAFETY: the window outlives this call, on the thread that made it, and the pointers
            // are to locals.
            unsafe {
                let style = GetWindowLongPtrW(self.0, GWL_EXSTYLE);
                let Some(alpha) = alpha else {
                    if style & layered != 0 {
                        SetLayeredWindowAttributes(self.0, 0, 255, LWA_ALPHA);
                        SetWindowLongPtrW(self.0, GWL_EXSTYLE, style & !layered);
                    }
                    return;
                };
                if style & layered == 0 {
                    SetWindowLongPtrW(self.0, GWL_EXSTYLE, style | layered);
                }
                let (mut now, mut flags) = (0, 0);
                let known = GetLayeredWindowAttributes(self.0, std::ptr::null_mut(), &mut now, &mut flags) != 0;
                if !known || flags & LWA_ALPHA == 0 || now != alpha {
                    SetLayeredWindowAttributes(self.0, 0, alpha, LWA_ALPHA);
                }
            }
        }
    }
}

#[cfg(target_os = "macos")]
mod native {
    use objc2::rc::Retained;
    use objc2_app_kit::{NSView, NSWindow};
    use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use winit::window::Window;

    pub struct System(Retained<NSWindow>);

    impl System {
        pub fn new(w: &Window) -> Result<Self, String> {
            let window = match w.window_handle().map(|h| h.as_raw()) {
                // SAFETY: the handle is winit's live NSView, and the app runs on the main thread.
                Ok(RawWindowHandle::AppKit(h)) => unsafe { h.ns_view.cast::<NSView>().as_ref() }.window(),
                _ => None,
            };
            window.map(Self).ok_or_else(|| "This window cannot be made see-through".into())
        }

        pub fn let_through(&self, w: &Window, on: bool) {
            if let Err(e) = w.set_cursor_hittest(!on) {
                log::warn!("see-through: {e}");
            }
        }

        pub fn fade(&self, _: &Window, alpha: Option<u8>) {
            self.0.setAlphaValue(f64::from(alpha.unwrap_or(255)) / 255.0);
        }
    }
}

#[cfg(all(unix, not(target_os = "macos")))]
mod native {
    use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use winit::window::Window;
    use x11rb::connection::Connection;
    use x11rb::errors::ReplyError;
    use x11rb::protocol::shape::{ConnectionExt as _, SK, SO};
    use x11rb::protocol::xproto::{AtomEnum, ClipOrdering, ConnectionExt as _, PropMode};
    use x11rb::rust_connection::RustConnection;
    use x11rb::wrapper::ConnectionExt as _;

    pub struct System {
        /// A connection of our own; winit keeps its to itself.
        x: RustConnection,
        window: u32,
        opacity: u32,
    }

    impl System {
        pub fn new(w: &Window) -> Result<Self, String> {
            let window = match w.window_handle().map(|h| h.as_raw()) {
                Ok(RawWindowHandle::Xlib(h)) => h.window as u32,
                Ok(RawWindowHandle::Xcb(h)) => h.window.get(),
                _ => return Err("Wayland does not let a program stay on top of others. Start MyPaint with WAYLAND_DISPLAY set to nothing to use this".into()),
            };
            let no = |e: &dyn std::fmt::Display| format!("The window cannot be made see-through: {e}");
            let (x, screen) = x11rb::connect(None).map_err(|e| no(&e))?;
            let (opacity, blends) = Self::ask(&x, screen).map_err(|e| no(&e))?;
            if !blends {
                return Err("This desktop does not draw see-through windows. Switch on its compositor (desktop effects) first".into());
            }
            Ok(Self { x, window, opacity })
        }

        /// The name of the opacity property, and whether a compositor is there to heed it.
        fn ask(x: &RustConnection, screen: usize) -> Result<(u32, bool), ReplyError> {
            let opacity = x.intern_atom(false, b"_NET_WM_WINDOW_OPACITY")?.reply()?.atom;
            let compositor = x.intern_atom(false, format!("_NET_WM_CM_S{screen}").as_bytes())?.reply()?.atom;
            Ok((opacity, x.get_selection_owner(compositor)?.reply()?.owner != x11rb::NONE))
        }

        /// winit has this too, but its way back leaves the window deaf outside the size it had then.
        pub fn let_through(&self, _: &Window, on: bool) {
            let done = if on {
                self.x.shape_rectangles(SO::SET, SK::INPUT, ClipOrdering::UNSORTED, self.window, 0, 0, &[]).map(drop)
            } else {
                self.x.shape_mask(SO::SET, SK::INPUT, self.window, 0, 0, x11rb::NONE).map(drop)
            };
            self.sent(done);
        }

        pub fn fade(&self, _: &Window, alpha: Option<u8>) {
            let done = match alpha {
                Some(a) => self.x.change_property32(PropMode::REPLACE, self.window, self.opacity, AtomEnum::CARDINAL, &[u32::from(a) * 0x0101_0101]).map(drop),
                None => self.x.delete_property(self.window, self.opacity).map(drop),
            };
            self.sent(done);
        }

        fn sent(&self, done: Result<(), x11rb::errors::ConnectionError>) {
            if let Err(e) = done.and_then(|()| self.x.flush()) {
                log::warn!("see-through: {e}");
            }
        }
    }
}
