//! Dragging local files out of the window to the file manager, which
//! winit cannot start. The shell builds the data object of the files, as
//! Explorer's own, and runs the drag with its default drop source.

use std::path::PathBuf;

use windows::Win32::Foundation::{E_FAIL, HWND};
use windows::Win32::System::Com::IDataObject;
use windows::Win32::System::Ole::{DROPEFFECT_COPY, DROPEFFECT_NONE};
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::Shell::{
    BHID_DataObject, ILCreateFromPathW, ILFree, SHCreateShellItemArrayFromIDLists, SHDoDragDrop,
};
use windows::core::HSTRING;
use windows_sys::Win32::Graphics::Gdi::ValidateRect;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, GetCapture, VK_LBUTTON};
use windows_sys::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_LBUTTONUP};

/// Drags `paths` until they are let go; `Ok(true)` when a program took
/// them. The system runs its own loop meanwhile, so the frame waits.
pub fn drag_files(paths: &[PathBuf]) -> Result<bool, String> {
    // The frame read the button at its start; let go since, the system's
    // drag would drop the file at once wherever the pointer is.
    // SAFETY: no pointers; reads the button's state now.
    if unsafe { GetAsyncKeyState(i32::from(VK_LBUTTON)) } as u16 & 0x8000 == 0 {
        return Ok(false);
    }
    // SAFETY: each path is a valid wide string for the call; the lists it
    // returns are freed below.
    let lists: Vec<*mut ITEMIDLIST> =
        paths.iter().map(|path| unsafe { ILCreateFromPathW(&HSTRING::from(path.as_os_str())) }).collect();
    // The window holds the mouse since the button went down.
    // SAFETY: no arguments; a null answer is checked.
    let window = unsafe { GetCapture() };
    if !window.is_null() {
        // The frame that starts the drag runs inside winit's WM_PAINT; left
        // invalid, the system's loop would send it again and again.
        // SAFETY: `window` is this thread's window; a null rect is all of it.
        unsafe { ValidateRect(window, std::ptr::null()) };
    }
    let dragged = drag_lists(&lists, HWND(window));
    for list in lists.into_iter().filter(|list| !list.is_null()) {
        // SAFETY: made by ILCreateFromPathW and freed once.
        unsafe { ILFree(Some(list)) };
    }
    // Before the system's loop ran the button is still down and winit
    // still holds the mouse: a release posted now would hand the real one
    // to another program.
    if dragged.is_ok() && !window.is_null() {
        // The system's loop took the release of the button; winit gets one,
        // so egui does not keep the button down.
        // SAFETY: posting to this thread's window with no pointers.
        unsafe { PostMessageW(window, WM_LBUTTONUP, 0, 0) };
    }
    dragged.map_err(|error| error.message())
}

fn drag_lists(lists: &[*mut ITEMIDLIST], window: HWND) -> windows::core::Result<bool> {
    if lists.is_empty() || lists.iter().any(|list| list.is_null()) {
        return Err(E_FAIL.into());
    }
    let lists: Vec<*const ITEMIDLIST> = lists.iter().map(|list| list.cast_const()).collect();
    // SAFETY: the lists are valid for the calls, and the COM objects are
    // released when dropped. winit initialized OLE on this thread.
    unsafe {
        let items = SHCreateShellItemArrayFromIDLists(&lists)?;
        let data: IDataObject = items.BindToHandler(None, &BHID_DataObject)?;
        let effect =
            SHDoDragDrop(Some(window).filter(|window| !window.is_invalid()), &data, None, DROPEFFECT_COPY)?;
        Ok(effect != DROPEFFECT_NONE)
    }
}
