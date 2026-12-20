//! Asks the platform to deliver system shortcuts (Alt+Tab, Super, Alt+F4)
//! to the window while the remote screen has focus. Each platform decides
//! whether to allow it: GNOME asks the user once, an X11 window manager may
//! hold its own grab, and Windows only lets a hook see the keys.

use raw_window_handle::{HasDisplayHandle, HasWindowHandle, RawDisplayHandle, RawWindowHandle};

pub struct KeyboardGrab {
    platform: Option<Platform>,
    active: bool,
}

enum Platform {
    #[cfg(target_os = "linux")]
    Wayland(Box<wayland::Inhibitor>),
    #[cfg(target_os = "linux")]
    X11(Box<x11::Grab>),
    #[cfg(windows)]
    Windows(windows::Hook),
}

impl KeyboardGrab {
    pub fn new(window: &(impl HasWindowHandle + HasDisplayHandle), ctx: &eframe::egui::Context) -> Self {
        let platform = match (window.window_handle(), window.display_handle()) {
            (Ok(window), Ok(display)) => Platform::new(window.as_raw(), display.as_raw(), ctx),
            _ => None,
        };
        Self { platform, active: false }
    }

    /// No platform capture, as for a window the platform grab does not
    /// belong to.
    pub fn unavailable() -> Self {
        Self { platform: None, active: false }
    }

    /// Whether the platform offers a way to capture system shortcuts.
    pub fn available(&self) -> bool {
        self.platform.is_some()
    }

    /// Whether the remote screen holds the keyboard.
    pub fn is_active(&self) -> bool {
        self.active
    }

    pub fn set_active(&mut self, active: bool) {
        if self.active == active {
            return;
        }
        self.active = active;
        match &mut self.platform {
            #[cfg(target_os = "linux")]
            Some(Platform::Wayland(inhibitor)) => inhibitor.set_active(active),
            #[cfg(target_os = "linux")]
            Some(Platform::X11(grab)) => grab.set_active(active),
            #[cfg(windows)]
            Some(Platform::Windows(hook)) => hook.set_active(active),
            None => {}
        }
    }

    /// Keys the platform kept from the window and handed over instead, as
    /// (keysym, pressed). Only the Windows hook produces them; elsewhere the
    /// keys arrive through the normal window events.
    pub fn take_keys(&mut self) -> Vec<(u32, bool)> {
        match &mut self.platform {
            #[cfg(windows)]
            Some(Platform::Windows(hook)) => hook.take_keys(),
            _ => Vec::new(),
        }
    }
}

impl Drop for KeyboardGrab {
    fn drop(&mut self) {
        self.set_active(false);
    }
}

impl Platform {
    #[allow(unused_variables)]
    fn new(window: RawWindowHandle, display: RawDisplayHandle, ctx: &eframe::egui::Context) -> Option<Self> {
        match (window, display) {
            #[cfg(target_os = "linux")]
            (RawWindowHandle::Wayland(window), RawDisplayHandle::Wayland(display)) => {
                // SAFETY: both pointers come from the live winit window, which
                // outlives the app and therefore this grab.
                unsafe { wayland::Inhibitor::new(display.display.as_ptr(), window.surface.as_ptr()) }
                    .map(|inhibitor| Platform::Wayland(Box::new(inhibitor)))
            }
            #[cfg(target_os = "linux")]
            (RawWindowHandle::Xlib(window), RawDisplayHandle::Xlib(display)) => {
                x11::Grab::new(display.display?.as_ptr(), window.window)
                    .map(|grab| Platform::X11(Box::new(grab)))
            }
            #[cfg(windows)]
            (RawWindowHandle::Win32(window), _) => {
                Some(Platform::Windows(windows::Hook::new(window.hwnd.get(), ctx.clone())))
            }
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::KeyboardGrab;

    #[test]
    fn without_a_platform_grab_the_state_still_follows_the_focus() {
        let mut grab = KeyboardGrab::unavailable();
        assert!(!grab.available());
        grab.set_active(true);
        assert!(grab.is_active());
        grab.set_active(true);
        assert!(grab.is_active());
        assert!(grab.take_keys().is_empty(), "only the Windows hook hands keys over");
        grab.set_active(false);
        assert!(!grab.is_active());
    }
}

#[cfg(target_os = "linux")]
mod wayland {
    use std::ffi::c_void;

    use wayland_client::backend::{Backend, ObjectId};
    use wayland_client::globals::{GlobalListContents, registry_queue_init};
    use wayland_client::protocol::wl_registry::WlRegistry;
    use wayland_client::protocol::wl_seat::WlSeat;
    use wayland_client::protocol::wl_surface::WlSurface;
    use wayland_client::{Connection, Dispatch, EventQueue, Proxy, QueueHandle};
    use wayland_protocols::wp::keyboard_shortcuts_inhibit::zv1::client::zwp_keyboard_shortcuts_inhibit_manager_v1::ZwpKeyboardShortcutsInhibitManagerV1 as Manager;
    use wayland_protocols::wp::keyboard_shortcuts_inhibit::zv1::client::zwp_keyboard_shortcuts_inhibitor_v1::ZwpKeyboardShortcutsInhibitorV1;

    /// zwp_keyboard_shortcuts_inhibit_manager_v1 on winit's own connection.
    pub struct Inhibitor {
        connection: Connection,
        queue: EventQueue<State>,
        manager: Manager,
        seat: WlSeat,
        surface: WlSurface,
        inhibitor: Option<ZwpKeyboardShortcutsInhibitorV1>,
    }

    pub struct State;

    impl Inhibitor {
        /// # Safety
        /// `display` must be a live `wl_display` and `surface` a `wl_surface`
        /// on it, both valid for as long as the returned value.
        pub unsafe fn new(display: *mut c_void, surface: *mut c_void) -> Option<Self> {
            // SAFETY: the caller keeps `display` a live wl_display while this lives.
            let backend = unsafe { Backend::from_foreign_display(display.cast()) };
            let connection = Connection::from_backend(backend);
            let (globals, queue) = registry_queue_init::<State>(&connection).ok()?;
            let handle = queue.handle();
            let manager: Manager = globals.bind(&handle, 1..=1, ()).ok()?;
            let seat: WlSeat = globals.bind(&handle, 1..=1, ()).ok()?;
            // SAFETY: the caller keeps `surface` a wl_surface on this display.
            let id = unsafe { ObjectId::from_ptr(WlSurface::interface(), surface.cast()) }.ok()?;
            let surface = WlSurface::from_id(&connection, id).ok()?;
            Some(Self { connection, queue, manager, seat, surface, inhibitor: None })
        }

        pub fn set_active(&mut self, active: bool) {
            if active && self.inhibitor.is_none() {
                let handle: QueueHandle<State> = self.queue.handle();
                self.inhibitor = Some(self.manager.inhibit_shortcuts(&self.surface, &self.seat, &handle, ()));
            } else if !active && let Some(inhibitor) = self.inhibitor.take() {
                inhibitor.destroy();
            }
            // Seat and inhibitor events are not needed; drain them so the
            // queue does not grow.
            let _ = self.queue.dispatch_pending(&mut State);
            let _ = self.connection.flush();
        }
    }

    impl Dispatch<WlRegistry, GlobalListContents> for State {
        fn event(
            _: &mut Self,
            _: &WlRegistry,
            _: <WlRegistry as Proxy>::Event,
            _: &GlobalListContents,
            _: &Connection,
            _: &QueueHandle<Self>,
        ) {
        }
    }

    impl Dispatch<WlSeat, ()> for State {
        fn event(
            _: &mut Self,
            _: &WlSeat,
            _: <WlSeat as Proxy>::Event,
            _: &(),
            _: &Connection,
            _: &QueueHandle<Self>,
        ) {
        }
    }

    impl Dispatch<Manager, ()> for State {
        fn event(
            _: &mut Self,
            _: &Manager,
            _: <Manager as Proxy>::Event,
            _: &(),
            _: &Connection,
            _: &QueueHandle<Self>,
        ) {
        }
    }

    impl Dispatch<ZwpKeyboardShortcutsInhibitorV1, ()> for State {
        fn event(
            _: &mut Self,
            _: &ZwpKeyboardShortcutsInhibitorV1,
            _: <ZwpKeyboardShortcutsInhibitorV1 as Proxy>::Event,
            _: &(),
            _: &Connection,
            _: &QueueHandle<Self>,
        ) {
        }
    }
}

#[cfg(target_os = "linux")]
mod x11 {
    use std::ffi::{c_ulong, c_void};

    use x11_dl::xlib::{self, Xlib};

    /// XGrabKeyboard on winit's own Xlib connection, so the grabbed keys
    /// still arrive as window events.
    pub struct Grab {
        xlib: Xlib,
        display: *mut xlib::Display,
        window: c_ulong,
    }

    impl Grab {
        pub fn new(display: *mut c_void, window: c_ulong) -> Option<Self> {
            Some(Self { xlib: Xlib::open().ok()?, display: display.cast(), window })
        }

        pub fn set_active(&mut self, active: bool) {
            // SAFETY: the display and window belong to the live winit window,
            // and these calls run on its thread.
            unsafe {
                if active {
                    (self.xlib.XGrabKeyboard)(
                        self.display,
                        self.window,
                        xlib::True,
                        xlib::GrabModeAsync,
                        xlib::GrabModeAsync,
                        xlib::CurrentTime,
                    );
                } else {
                    (self.xlib.XUngrabKeyboard)(self.display, xlib::CurrentTime);
                }
                (self.xlib.XFlush)(self.display);
            }
        }
    }
}

#[cfg(windows)]
mod windows {
    use std::collections::HashSet;
    use std::sync::Mutex;

    use trinect_rfb::keysym;
    use windows_sys::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        GetAsyncKeyState, VK_APPS, VK_CONTROL, VK_ESCAPE, VK_F4, VK_LWIN, VK_RWIN, VK_SPACE, VK_TAB,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CallNextHookEx, GetForegroundWindow, HC_ACTION, HHOOK, KBDLLHOOKSTRUCT, LLKHF_ALTDOWN,
        SetWindowsHookExW, UnhookWindowsHookEx, WH_KEYBOARD_LL, WM_KEYDOWN, WM_SYSKEYDOWN,
    };

    struct HookState {
        window: isize,
        active: bool,
        keys: Vec<(u32, bool)>,
        /// Virtual keys whose press was kept, so their release is kept too.
        held: HashSet<u32>,
        ctx: eframe::egui::Context,
    }

    impl HookState {
        /// Whether the hook keeps the key from Windows, queued for the
        /// remote screen. A kept press holds its release too, even when Alt
        /// is already up, so the remote side never sees a key stuck down.
        fn keep(&mut self, vk: u32, pressed: bool, alt: bool, ctrl: bool) -> bool {
            let keep = if pressed { system_shortcut(vk, alt, ctrl) } else { None };
            let release_of_kept = !pressed && self.held.remove(&vk);
            let Some(sym) =
                keep.or_else(|| release_of_kept.then(|| system_shortcut(vk, true, true)).flatten())
            else {
                return false;
            };
            if pressed {
                self.held.insert(vk);
            }
            self.keys.push((sym, pressed));
            true
        }
    }

    static STATE: Mutex<Option<HookState>> = Mutex::new(None);

    /// Low-level keyboard hook: Windows handles Alt+Tab, the Windows key and
    /// Alt+F4 before any window sees them, so the hook takes them first.
    pub struct Hook {
        hook: HHOOK,
    }

    impl Hook {
        pub fn new(window: isize, ctx: eframe::egui::Context) -> Self {
            *STATE.lock().expect("hook state poisoned") =
                Some(HookState { window, active: false, keys: Vec::new(), held: HashSet::new(), ctx });
            // SAFETY: installs a hook for this thread's message loop, which
            // winit runs; removed in Drop.
            let hook = unsafe {
                SetWindowsHookExW(WH_KEYBOARD_LL, Some(hook_proc), GetModuleHandleW(std::ptr::null()), 0)
            };
            Self { hook }
        }

        pub fn set_active(&mut self, active: bool) {
            if let Some(state) = STATE.lock().expect("hook state poisoned").as_mut() {
                state.active = active;
            }
        }

        pub fn take_keys(&mut self) -> Vec<(u32, bool)> {
            STATE
                .lock()
                .expect("hook state poisoned")
                .as_mut()
                .map(|state| std::mem::take(&mut state.keys))
                .unwrap_or_default()
        }
    }

    impl Drop for Hook {
        fn drop(&mut self) {
            if !self.hook.is_null() {
                // SAFETY: the handle came from SetWindowsHookExW.
                unsafe { UnhookWindowsHookEx(self.hook) };
            }
            *STATE.lock().expect("hook state poisoned") = None;
        }
    }

    fn system_shortcut(vk: u32, alt: bool, ctrl: bool) -> Option<u32> {
        Some(match vk {
            v if v == u32::from(VK_LWIN) => keysym::SUPER_L,
            v if v == u32::from(VK_RWIN) => keysym::SUPER_R,
            v if v == u32::from(VK_APPS) => keysym::MENU,
            v if v == u32::from(VK_TAB) && alt => keysym::TAB,
            v if v == u32::from(VK_ESCAPE) && (alt || ctrl) => keysym::ESCAPE,
            v if v == u32::from(VK_F4) && alt => keysym::function_key(4),
            v if v == u32::from(VK_SPACE) && alt => u32::from(' '),
            _ => return None,
        })
    }

    unsafe extern "system" fn hook_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
        if code == HC_ACTION as i32 {
            // SAFETY: for WH_KEYBOARD_LL, lparam points to a KBDLLHOOKSTRUCT.
            let info = unsafe { &*(lparam as *const KBDLLHOOKSTRUCT) };
            let pressed = matches!(wparam as u32, WM_KEYDOWN | WM_SYSKEYDOWN);
            // try_lock: never block the system-wide input path.
            if let Ok(mut guard) = STATE.try_lock()
                && let Some(state) = guard.as_mut()
                && state.active
                // SAFETY: takes no arguments and only reads the foreground window.
                && unsafe { GetForegroundWindow() } as isize == state.window
            {
                let alt = info.flags & LLKHF_ALTDOWN != 0;
                // SAFETY: reads the state of one virtual key, a plain integer.
                let ctrl = unsafe { GetAsyncKeyState(i32::from(VK_CONTROL)) } as u16 & 0x8000 != 0;
                if state.keep(info.vkCode, pressed, alt, ctrl) {
                    state.ctx.request_repaint();
                    return 1;
                }
            }
        }
        // SAFETY: passes on the arguments the system gave this hook, unchanged.
        unsafe { CallNextHookEx(std::ptr::null_mut(), code, wparam, lparam) }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        fn state() -> HookState {
            HookState {
                window: 0,
                active: true,
                keys: Vec::new(),
                held: HashSet::new(),
                ctx: eframe::egui::Context::default(),
            }
        }

        #[test]
        fn system_shortcuts_need_their_modifier() {
            let (tab, f4, esc) = (u32::from(VK_TAB), u32::from(VK_F4), u32::from(VK_ESCAPE));
            assert_eq!(system_shortcut(u32::from(VK_LWIN), false, false), Some(keysym::SUPER_L));
            assert_eq!(system_shortcut(tab, true, false), Some(keysym::TAB));
            assert_eq!(system_shortcut(tab, false, false), None, "plain Tab reaches the window");
            assert_eq!(system_shortcut(f4, true, false), Some(keysym::function_key(4)));
            assert_eq!(system_shortcut(f4, false, false), None);
            assert_eq!(system_shortcut(esc, false, true), Some(keysym::ESCAPE));
            assert_eq!(system_shortcut(esc, false, false), None);
        }

        #[test]
        fn the_release_of_a_kept_key_is_kept_after_alt_goes_up() {
            let mut state = state();
            let tab = u32::from(VK_TAB);
            assert!(state.keep(tab, true, true, false));
            assert!(state.keep(tab, false, false, false), "Alt released first");
            assert_eq!(state.keys, [(keysym::TAB, true), (keysym::TAB, false)]);
            assert!(state.held.is_empty());
        }

        #[test]
        fn keys_that_are_not_shortcuts_go_to_windows() {
            let mut state = state();
            let tab = u32::from(VK_TAB);
            assert!(!state.keep(tab, true, false, false));
            assert!(!state.keep(tab, false, true, false), "a release whose press was not kept");
            assert!(state.keys.is_empty());
        }
    }
}
