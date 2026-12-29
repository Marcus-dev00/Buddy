//! OLE `IDropTarget` for accepting dragged files onto the Dynamic Island pill/shelf.
//! Always reports `DROPEFFECT_COPY` so dropping onto Buddy never deletes or moves originals.

use std::path::PathBuf;
use windows::Win32::Foundation::{HWND, POINTL};
use windows::Win32::System::Com::{
    IDataObject, DVASPECT_CONTENT, FORMATETC, TYMED_HGLOBAL,
};
use windows::Win32::System::Ole::{
    RegisterDragDrop, ReleaseStgMedium, RevokeDragDrop, IDropTarget, IDropTarget_Impl,
    DROPEFFECT, DROPEFFECT_COPY, DROPEFFECT_NONE,
};
use windows::Win32::System::SystemServices::MODIFIERKEYS_FLAGS;
use windows::Win32::UI::Shell::{DragQueryFileW, HDROP};
use windows_core::{implement, Ref, Result};

use crate::events::{AppEvent, EventBus};

const CF_HDROP: u16 = 15;

#[implement(IDropTarget)]
struct ShelfDropTarget {
    bus: EventBus,
}

impl ShelfDropTarget {
    fn has_hdrop(data_obj: &IDataObject) -> bool {
        let fmt = FORMATETC {
            cfFormat: CF_HDROP,
            ptd: std::ptr::null_mut(),
            dwAspect: DVASPECT_CONTENT.0,
            lindex: -1,
            tymed: TYMED_HGLOBAL.0 as u32,
        };
        unsafe { data_obj.QueryGetData(&fmt).is_ok() }
    }

    fn read_paths(data_obj: &IDataObject) -> Vec<PathBuf> {
        let fmt = FORMATETC {
            cfFormat: CF_HDROP,
            ptd: std::ptr::null_mut(),
            dwAspect: DVASPECT_CONTENT.0,
            lindex: -1,
            tymed: TYMED_HGLOBAL.0 as u32,
        };
        let mut out = Vec::new();
        unsafe {
            let Ok(mut medium) = data_obj.GetData(&fmt) else {
                return out;
            };
            let hdrop = HDROP(medium.u.hGlobal.0);
            let count = DragQueryFileW(hdrop, u32::MAX, None);
            for i in 0..count {
                let len = DragQueryFileW(hdrop, i, None);
                if len == 0 {
                    continue;
                }
                let mut buf = vec![0u16; (len + 1) as usize];
                let got = DragQueryFileW(hdrop, i, Some(&mut buf));
                if got > 0 {
                    out.push(PathBuf::from(String::from_utf16_lossy(&buf[..got as usize])));
                }
            }
            ReleaseStgMedium(&mut medium);
        }
        out
    }
}

impl IDropTarget_Impl for ShelfDropTarget_Impl {
    fn DragEnter(
        &self,
        pdataobj: Ref<IDataObject>,
        _grfkeystate: MODIFIERKEYS_FLAGS,
        _pt: &POINTL,
        pdweffect: *mut DROPEFFECT,
    ) -> Result<()> {
        let ok = pdataobj.as_ref().map(ShelfDropTarget::has_hdrop).unwrap_or(false);
        unsafe {
            if !pdweffect.is_null() {
                *pdweffect = if ok { DROPEFFECT_COPY } else { DROPEFFECT_NONE };
            }
        }
        if ok {
            self.bus.send(AppEvent::DragHoverStart);
        }
        Ok(())
    }

    fn DragOver(
        &self,
        _grfkeystate: MODIFIERKEYS_FLAGS,
        _pt: &POINTL,
        pdweffect: *mut DROPEFFECT,
    ) -> Result<()> {
        unsafe {
            if !pdweffect.is_null() {
                *pdweffect = DROPEFFECT_COPY;
            }
        }
        Ok(())
    }

    fn DragLeave(&self) -> Result<()> {
        Ok(())
    }

    fn Drop(
        &self,
        pdataobj: Ref<IDataObject>,
        _grfkeystate: MODIFIERKEYS_FLAGS,
        _pt: &POINTL,
        pdweffect: *mut DROPEFFECT,
    ) -> Result<()> {
        let paths = pdataobj
            .as_ref()
            .map(ShelfDropTarget::read_paths)
            .unwrap_or_default();
        if !paths.is_empty() {
            self.bus.send(AppEvent::FilesDropped(paths));
        }
        unsafe {
            if !pdweffect.is_null() {
                *pdweffect = DROPEFFECT_COPY;
            }
        }
        Ok(())
    }
}

pub fn register_drop_target(hwnd: HWND, bus: EventBus) -> Result<()> {
    let target: IDropTarget = ShelfDropTarget { bus }.into();
    unsafe { RegisterDragDrop(hwnd, &target) }
}

pub fn revoke_drop_target(hwnd: HWND) {
    unsafe {
        let _ = RevokeDragDrop(hwnd);
    }
}
