//! Whether a window place kept from an earlier session still falls on a
//! monitor, so a session window does not open on a screen unplugged
//! since then.

/// A rectangle of the desktop in physical pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Area {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

impl Area {
    /// At least a corner of 64 by 64 pixels in common, enough to grab the
    /// title bar.
    fn overlaps(self, other: Area) -> bool {
        const GRIP: i32 = 64;
        let left = self.x.max(other.x);
        let right = (self.x + self.width).min(other.x + other.width);
        let top = self.y.max(other.y);
        let bottom = (self.y + self.height).min(other.y + other.height);
        right - left >= GRIP.min(self.width) && bottom - top >= GRIP.min(self.height)
    }
}

/// `None` when the platform does not tell (Wayland, where the compositor
/// places windows anyway, or no X server).
pub fn shows(place: Area) -> Option<bool> {
    monitors().map(|monitors| monitors.iter().any(|monitor| place.overlaps(*monitor)))
}

#[cfg(target_os = "linux")]
fn monitors() -> Option<Vec<Area>> {
    use x11_dl::{xlib, xrandr};

    std::env::var_os("DISPLAY")?;
    let xlib = xlib::Xlib::open().ok()?;
    let randr = xrandr::Xrandr::open().ok()?;
    // SAFETY: a display of its own, closed before returning; the monitor
    // list is read before it is freed.
    unsafe {
        let display = (xlib.XOpenDisplay)(std::ptr::null());
        if display.is_null() {
            return None;
        }
        let root = (xlib.XDefaultRootWindow)(display);
        let mut count = 0;
        let list = (randr.XRRGetMonitors)(display, root, xlib::True, &mut count);
        let monitors = if list.is_null() {
            None
        } else {
            let found = std::slice::from_raw_parts(list, usize::try_from(count).unwrap_or(0))
                .iter()
                .map(|monitor| Area {
                    x: monitor.x,
                    y: monitor.y,
                    width: monitor.width,
                    height: monitor.height,
                })
                .collect();
            (randr.XRRFreeMonitors)(list);
            Some(found)
        };
        (xlib.XCloseDisplay)(display);
        monitors.filter(|found: &Vec<Area>| !found.is_empty())
    }
}

#[cfg(windows)]
fn monitors() -> Option<Vec<Area>> {
    use windows_sys::Win32::Foundation::{LPARAM, RECT};
    use windows_sys::Win32::Graphics::Gdi::{EnumDisplayMonitors, HDC, HMONITOR};
    use windows_sys::core::BOOL;

    unsafe extern "system" fn each(_: HMONITOR, _: HDC, rect: *mut RECT, found: LPARAM) -> BOOL {
        // SAFETY: `found` is the vector passed below, alive for the call,
        // and `rect` the monitor's rectangle given by the system.
        let (found, rect) = unsafe { (&mut *(found as *mut Vec<Area>), &*rect) };
        found.push(Area {
            x: rect.left,
            y: rect.top,
            width: rect.right - rect.left,
            height: rect.bottom - rect.top,
        });
        1
    }

    let mut found: Vec<Area> = Vec::new();
    // SAFETY: the callback only pushes into `found`, which outlives the
    // call.
    let listed = unsafe {
        EnumDisplayMonitors(
            std::ptr::null_mut(),
            std::ptr::null(),
            Some(each),
            &mut found as *mut Vec<Area> as LPARAM,
        )
    };
    (listed != 0 && !found.is_empty()).then_some(found)
}

#[cfg(not(any(target_os = "linux", windows)))]
fn monitors() -> Option<Vec<Area>> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn area(x: i32, y: i32, width: i32, height: i32) -> Area {
        Area { x, y, width, height }
    }

    #[test]
    fn a_place_needs_a_grip_on_some_monitor() {
        let monitor = area(0, 0, 1920, 1080);
        assert!(area(100, 100, 800, 600).overlaps(monitor));
        // On the second monitor, unplugged: nothing in common.
        assert!(!area(2000, 100, 800, 600).overlaps(monitor));
        // Hanging off the edge with a corner of 30 pixels left.
        assert!(!area(1890, 100, 800, 600).overlaps(monitor));
        assert!(area(1800, 100, 800, 600).overlaps(monitor));
        assert!(!area(-500, 1050, 800, 600).overlaps(monitor));
    }
}
