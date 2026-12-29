//! Native Shell `IDataObject` + `DoDragDrop` drag-out from File Shelf in Copy or Move mode.

use std::path::PathBuf;
use windows::Win32::Foundation::{DRAGDROP_S_CANCEL, DRAGDROP_S_DROP, DRAGDROP_S_USEDEFAULTCURSORS, S_OK};
use windows_core::BOOL;
use windows::Win32::System::Com::IDataObject;
use windows::Win32::System::Ole::{
    DoDragDrop, IDropSource, IDropSource_Impl, DROPEFFECT, DROPEFFECT_COPY, DROPEFFECT_MOVE,
};
use windows::Win32::System::SystemServices::{MK_LBUTTON, MODIFIERKEYS_FLAGS};
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::Shell::{
    BHID_DataObject, ILFree, SHCreateShellItemArrayFromIDLists, SHParseDisplayName,
};
use windows_core::{implement, HRESULT, PCWSTR};

#[implement(IDropSource)]
struct ShelfDropSource;

impl IDropSource_Impl for ShelfDropSource_Impl {
    fn QueryContinueDrag(
        &self,
        fescapepressed: BOOL,
        grfkeystate: MODIFIERKEYS_FLAGS,
    ) -> HRESULT {
        if fescapepressed.as_bool() {
            return DRAGDROP_S_CANCEL;
        }
        if (grfkeystate & MK_LBUTTON).0 == 0 {
            return DRAGDROP_S_DROP;
        }
        S_OK
    }

    fn GiveFeedback(&self, _dweffect: DROPEFFECT) -> HRESULT {
        DRAGDROP_S_USEDEFAULTCURSORS
    }
}

/// Starts a native Windows OLE drag-out operation for the given existing paths.
/// Returns `true` when the target accepted the drop.
pub fn start_file_drag_out(paths: &[PathBuf], move_mode: bool) -> bool {
    let valid: Vec<&PathBuf> = paths.iter().filter(|p| p.exists()).collect();
    if valid.is_empty() {
        return false;
    }

    let mut pidls: Vec<*mut ITEMIDLIST> = Vec::with_capacity(valid.len());
    unsafe {
        for p in valid {
            let mut wide: Vec<u16> = p.to_string_lossy().encode_utf16().collect();
            wide.push(0);
            let mut pidl: *mut ITEMIDLIST = std::ptr::null_mut();
            if SHParseDisplayName(PCWSTR(wide.as_ptr()), None, &mut pidl, 0, None).is_ok()
                && !pidl.is_null()
            {
                pidls.push(pidl);
            }
        }
        if pidls.is_empty() {
            return false;
        }

        let const_pidls: Vec<*const ITEMIDLIST> = pidls.iter().map(|&p| p as *const _).collect();
        let data_obj: Option<IDataObject> = SHCreateShellItemArrayFromIDLists(&const_pidls)
            .ok()
            .and_then(|arr| arr.BindToHandler(None, &BHID_DataObject).ok());

        for p in pidls {
            ILFree(Some(p as *const _));
        }

        let Some(data_obj) = data_obj else {
            return false;
        };
        let source: IDropSource = ShelfDropSource.into();
        let allowed = if move_mode {
            DROPEFFECT_MOVE | DROPEFFECT_COPY
        } else {
            DROPEFFECT_COPY
        };
        let mut out_effect = DROPEFFECT::default();
        let hr = DoDragDrop(&data_obj, &source, allowed, &mut out_effect);
        hr == DRAGDROP_S_DROP
    }
}
