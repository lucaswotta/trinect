//! Dragging local files out of the window to the file manager, which
//! winit cannot start. The shell builds the data object of the files, as
//! Explorer's own, and runs the drag with its default drop source.

use std::path::PathBuf;

use windows::Win32::Foundation::E_FAIL;
use windows::Win32::System::Com::IDataObject;
use windows::Win32::System::Ole::{DROPEFFECT_COPY, DROPEFFECT_NONE};
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::Shell::{
    BHID_DataObject, ILCreateFromPathW, ILFree, SHCreateShellItemArrayFromIDLists, SHDoDragDrop,
};
use windows::core::HSTRING;

/// Drags `paths` until they are let go; `Ok(true)` when a program took
/// them. The system runs its own loop meanwhile, so the frame waits.
pub fn drag_files(paths: &[PathBuf]) -> Result<bool, String> {
    // SAFETY: each path is a valid wide string for the call; the lists it
    // returns are freed below.
    let lists: Vec<*mut ITEMIDLIST> =
        paths.iter().map(|path| unsafe { ILCreateFromPathW(&HSTRING::from(path.as_os_str())) }).collect();
    let dragged = drag_lists(&lists);
    for list in lists.into_iter().filter(|list| !list.is_null()) {
        // SAFETY: made by ILCreateFromPathW and freed once.
        unsafe { ILFree(Some(list)) };
    }
    dragged.map_err(|error| error.message())
}

fn drag_lists(lists: &[*mut ITEMIDLIST]) -> windows::core::Result<bool> {
    if lists.is_empty() || lists.iter().any(|list| list.is_null()) {
        return Err(E_FAIL.into());
    }
    let lists: Vec<*const ITEMIDLIST> = lists.iter().map(|list| list.cast_const()).collect();
    // SAFETY: the lists are valid for the calls, and the COM objects are
    // released when dropped. winit initialized OLE on this thread.
    unsafe {
        let items = SHCreateShellItemArrayFromIDLists(&lists)?;
        let data: IDataObject = items.BindToHandler(None, &BHID_DataObject)?;
        let effect = SHDoDragDrop(None, &data, None, DROPEFFECT_COPY)?;
        Ok(effect != DROPEFFECT_NONE)
    }
}
