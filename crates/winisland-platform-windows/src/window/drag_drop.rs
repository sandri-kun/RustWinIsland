use std::cell::Cell;
use std::ffi::OsString;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::PathBuf;
use std::rc::Rc;

use windows::Win32::Foundation::{
    DRAGDROP_S_CANCEL, DRAGDROP_S_DROP, DRAGDROP_S_USEDEFAULTCURSORS, E_INVALIDARG, ERROR_SUCCESS,
    GetLastError, HGLOBAL, HWND, POINTL, SetLastError,
};
use windows::Win32::System::Com::{
    DVASPECT_CONTENT, FORMATETC, IDataObject, STGMEDIUM, STGMEDIUM_0, TYMED_HGLOBAL,
};
use windows::Win32::System::DataExchange::RegisterClipboardFormatW;
use windows::Win32::System::Memory::{
    GMEM_MOVEABLE, GMEM_ZEROINIT, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock,
};
use windows::Win32::System::Ole::{
    DROPEFFECT, DROPEFFECT_COPY, DROPEFFECT_NONE, DoDragDrop, IDropSource, IDropSource_Impl,
    IDropTarget, IDropTarget_Impl, OleInitialize, OleUninitialize, RegisterDragDrop,
    ReleaseStgMedium, RevokeDragDrop,
};
use windows::Win32::System::SystemServices::{MK_LBUTTON, MODIFIERKEYS_FLAGS};
use windows::Win32::UI::Shell::{CFSTR_INETURLW, DragQueryFileW, HDROP, SHCreateDataObject};
use windows::core::{BOOL, HRESULT, Ref, implement};
use winisland_platform::{DragItem, PlatformError, PlatformEvent, WindowId};

const FILES: u16 = 15;
const TEXT: u16 = 13;
const MAX_BYTES: usize = 1024 * 1024;

thread_local! {
    static OUTBOUND: Cell<bool> = const { Cell::new(false) };
}

fn format(kind: u16) -> FORMATETC {
    FORMATETC {
        cfFormat: kind,
        dwAspect: DVASPECT_CONTENT.0,
        lindex: -1,
        tymed: TYMED_HGLOBAL.0 as u32,
        ..Default::default()
    }
}

fn url_format() -> windows::core::Result<u16> {
    // SAFETY: CFSTR_INETURLW is a static, terminated clipboard format name.
    let format = unsafe { RegisterClipboardFormatW(CFSTR_INETURLW) };
    if format == 0 {
        return Err(windows::core::Error::from_thread());
    }
    u16::try_from(format).map_err(|_| E_INVALIDARG.into())
}

struct Medium(STGMEDIUM);

impl Drop for Medium {
    fn drop(&mut self) {
        // SAFETY: This wrapper owns the medium obtained from GetData or GlobalAlloc exactly once.
        unsafe { ReleaseStgMedium(&mut self.0) };
    }
}

fn read_items(data: &IDataObject) -> windows::core::Result<Vec<DragItem>> {
    // SAFETY: data is a live OLE data object and FORMATETC is readable during GetData.
    if let Ok(medium) = unsafe { data.GetData(&format(FILES)) } {
        let medium = Medium(medium);
        if medium.0.tymed != TYMED_HGLOBAL.0 as u32 {
            return Err(E_INVALIDARG.into());
        }
        // SAFETY: TYMED_HGLOBAL selects this union member; the medium remains owned until return.
        let drop = HDROP(unsafe { medium.0.u.hGlobal }.0);
        // SAFETY: The live CF_HDROP medium contains the shell-owned file list.
        let count = unsafe { DragQueryFileW(drop, u32::MAX, None) };
        if count == 0 || count > 64 {
            return Err(E_INVALIDARG.into());
        }
        let mut items = Vec::new();
        for index in 0..count {
            // SAFETY: index is within the file count and the medium remains live.
            let len = unsafe { DragQueryFileW(drop, index, None) };
            if len == 0 || len > 32767 {
                return Err(E_INVALIDARG.into());
            }
            let mut path = vec![0; len as usize + 1];
            // SAFETY: path has the queried capacity including the terminator.
            if unsafe { DragQueryFileW(drop, index, Some(&mut path)) } != len {
                return Err(E_INVALIDARG.into());
            }
            path.truncate(len as usize);
            let path = PathBuf::from(OsString::from_wide(&path));
            if !path.is_absolute() {
                return Err(E_INVALIDARG.into());
            }
            items.push(DragItem::File(path));
        }
        return Ok(items);
    }
    // SAFETY: The live object is asked for a bounded Unicode text medium.
    let medium = Medium(unsafe { data.GetData(&format(TEXT)) }.or_else(|_| {
        let kind = url_format()?;
        // SAFETY: data remains live while querying the registered Unicode URL format.
        unsafe { data.GetData(&format(kind)) }
    })?);
    if medium.0.tymed != TYMED_HGLOBAL.0 as u32 {
        return Err(E_INVALIDARG.into());
    }
    // SAFETY: The validated medium type selects hGlobal.
    let memory = unsafe { medium.0.u.hGlobal };
    // SAFETY: memory remains owned by medium throughout size, lock, and unlock.
    let bytes = unsafe { GlobalSize(memory) };
    if bytes == 0 || bytes > MAX_BYTES || !bytes.is_multiple_of(2) {
        return Err(E_INVALIDARG.into());
    }
    // SAFETY: GlobalLock maps this live global allocation until GlobalUnlock.
    let ptr = unsafe { GlobalLock(memory) }.cast::<u16>();
    if ptr.is_null() {
        return Err(windows::core::Error::from_thread());
    }
    // SAFETY: GlobalSize bounds the mapped allocation and HGLOBAL storage is aligned for u16.
    let wide = unsafe { std::slice::from_raw_parts(ptr, bytes / 2) };
    let text = wide
        .iter()
        .position(|c| *c == 0)
        .and_then(|end| String::from_utf16(&wide[..end]).ok());
    // GlobalUnlock returns FALSE when the last lock is released; GetLastError distinguishes failure.
    // SAFETY: This clears the thread-local error before balancing the successful lock.
    unsafe { SetLastError(ERROR_SUCCESS) };
    // SAFETY: memory is live and was locked exactly once by this function.
    if unsafe { GlobalUnlock(memory) }.is_err() {
        // SAFETY: Read immediately after GlobalUnlock on this same thread.
        let error = unsafe { GetLastError() };
        if error != ERROR_SUCCESS {
            return Err(error.into());
        }
    }
    let text = text
        .filter(|text| !text.is_empty() && text.len() <= MAX_BYTES)
        .ok_or(E_INVALIDARG)?;
    let item = if text.starts_with("https://") || text.starts_with("http://") {
        DragItem::Link(text)
    } else {
        DragItem::Text(text)
    };
    Ok(vec![item])
}

#[implement(IDropTarget)]
struct Target {
    id: WindowId,
    supported: Cell<bool>,
    acceptance: Rc<Cell<(bool, bool)>>,
}

impl Target {
    fn effect(&self, effect: *mut DROPEFFECT) -> windows::core::Result<()> {
        if effect.is_null() {
            return Err(E_INVALIDARG.into());
        }
        // SAFETY: OLE supplies a readable/writable effect for this synchronous callback.
        unsafe {
            *effect = if self.supported.get() && (*effect & DROPEFFECT_COPY) != DROPEFFECT_NONE {
                DROPEFFECT_COPY
            } else {
                DROPEFFECT_NONE
            };
        }
        Ok(())
    }
}

impl IDropTarget_Impl for Target_Impl {
    fn DragEnter(
        &self,
        data: Ref<IDataObject>,
        _: MODIFIERKEYS_FLAGS,
        _: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> windows::core::Result<()> {
        let (files, text) = self.acceptance.get();
        let url = url_format().ok();
        let supported = !OUTBOUND.with(Cell::get)
            && data.as_ref().is_some_and(|data| {
                // SAFETY: Both format descriptors remain live and QueryGetData does not transfer ownership.
                unsafe {
                    (files && data.QueryGetData(&format(FILES)).is_ok())
                        || (text && data.QueryGetData(&format(TEXT)).is_ok())
                        || (text
                            && url.is_some_and(|kind| data.QueryGetData(&format(kind)).is_ok()))
                }
            });
        self.supported.set(supported);
        self.effect(effect)?;
        if supported {
            super::r#loop::send_platform_event(PlatformEvent::DragEntered { id: self.id });
        }
        Ok(())
    }

    fn DragOver(
        &self,
        _: MODIFIERKEYS_FLAGS,
        _: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> windows::core::Result<()> {
        self.effect(effect)
    }

    fn DragLeave(&self) -> windows::core::Result<()> {
        self.supported.set(false);
        super::r#loop::send_platform_event(PlatformEvent::DragLeft { id: self.id });
        Ok(())
    }

    fn Drop(
        &self,
        data: Ref<IDataObject>,
        _: MODIFIERKEYS_FLAGS,
        _: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> windows::core::Result<()> {
        self.effect(effect)?;
        // SAFETY: effect was validated by effect() and belongs to this callback.
        if unsafe { *effect } == DROPEFFECT_NONE {
            return self.DragLeave();
        }
        let items = data
            .as_ref()
            .ok_or_else(|| windows::core::Error::from(E_INVALIDARG))
            .and_then(read_items);
        self.supported.set(false);
        match items {
            Ok(items) => super::r#loop::send_platform_event(PlatformEvent::DroppedItems {
                id: self.id,
                items,
            }),
            Err(error) => {
                // SAFETY: effect was checked above and remains writable until return.
                unsafe {
                    *effect = DROPEFFECT_NONE;
                }
                super::r#loop::send_platform_event(PlatformEvent::DragLeft { id: self.id });
                log::warn!("Cannot read dropped data: {error}");
            }
        }
        Ok(())
    }
}

pub(super) struct Registration {
    hwnd: HWND,
    acceptance: Rc<Cell<(bool, bool)>>,
}

impl Registration {
    pub(super) fn new(hwnd: HWND, id: WindowId) -> Result<Self, PlatformError> {
        // SAFETY: Registration is created and destroyed on the window thread; OLE requires STA.
        unsafe { OleInitialize(None) }.map_err(PlatformError::backend)?;
        let acceptance = Rc::new(Cell::new((true, false)));
        let target: IDropTarget = Target {
            id,
            supported: Cell::new(false),
            acceptance: acceptance.clone(),
        }
        .into();
        // SAFETY: hwnd stays live until Registration is dropped; OLE retains target on success.
        if let Err(error) = unsafe { RegisterDragDrop(hwnd, &target) } {
            // SAFETY: Balances this method's successful OleInitialize.
            unsafe { OleUninitialize() };
            return Err(PlatformError::backend(error));
        }
        Ok(Self { hwnd, acceptance })
    }

    pub(super) fn set_acceptance(&self, files: bool, text: bool) {
        self.acceptance.set((files, text));
    }
}

impl Drop for Registration {
    fn drop(&mut self) {
        // SAFETY: This registration owns a live hwnd and is released before its window.
        if let Err(error) = unsafe { RevokeDragDrop(self.hwnd) } {
            log::warn!("Cannot revoke drop target: {error}");
        }
        // SAFETY: Balances OleInitialize on this same thread after releasing the target.
        unsafe { OleUninitialize() };
    }
}

#[implement(IDropSource)]
struct Source;

impl IDropSource_Impl for Source_Impl {
    fn QueryContinueDrag(&self, escape: BOOL, keys: MODIFIERKEYS_FLAGS) -> HRESULT {
        if escape.as_bool() {
            DRAGDROP_S_CANCEL
        } else if keys & MK_LBUTTON == MODIFIERKEYS_FLAGS(0) {
            DRAGDROP_S_DROP
        } else {
            HRESULT(0)
        }
    }
    fn GiveFeedback(&self, _: DROPEFFECT) -> HRESULT {
        DRAGDROP_S_USEDEFAULTCURSORS
    }
}

pub(super) fn drag(item: DragItem) -> Result<bool, PlatformError> {
    // SAFETY: This reads the current physical mouse state without taking ownership of any handle.
    if unsafe { windows::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState(1) } >= 0 {
        return Ok(false);
    }
    let formats = match item {
        DragItem::File(path) => {
            if !path.is_absolute() || !path.exists() {
                return Err(PlatformError::Unavailable("stashed file no longer exists"));
            }
            // DROPFILES has a fixed twenty-byte header, followed by a double-NUL UTF-16 list.
            let mut bytes = vec![0_u8; 20];
            bytes[..4].copy_from_slice(&20_u32.to_le_bytes());
            bytes[16..20].copy_from_slice(&1_u32.to_le_bytes());
            for c in path.as_os_str().encode_wide().chain([0, 0]) {
                bytes.extend_from_slice(&c.to_le_bytes());
            }
            vec![(FILES, bytes)]
        }
        DragItem::Text(text) => {
            let bytes = text
                .encode_utf16()
                .chain([0])
                .flat_map(u16::to_le_bytes)
                .collect();
            vec![(TEXT, bytes)]
        }
        DragItem::Link(text) => {
            let bytes: Vec<_> = text
                .encode_utf16()
                .chain([0])
                .flat_map(u16::to_le_bytes)
                .collect();
            vec![
                (TEXT, bytes.clone()),
                (url_format().map_err(PlatformError::backend)?, bytes),
            ]
        }
    };
    // SAFETY: A live Registration holds OLE initialized on this thread; the shell creates an owned object.
    let data: IDataObject =
        unsafe { SHCreateDataObject(None, None, None) }.map_err(PlatformError::backend)?;
    for (kind, bytes) in formats {
        // SAFETY: The bounded allocation is owned below by Medium until SetData takes it.
        let memory: HGLOBAL = unsafe { GlobalAlloc(GMEM_MOVEABLE | GMEM_ZEROINIT, bytes.len()) }
            .map_err(PlatformError::backend)?;
        let medium = Medium(STGMEDIUM {
            tymed: TYMED_HGLOBAL.0 as u32,
            u: STGMEDIUM_0 { hGlobal: memory },
            ..Default::default()
        });
        // SAFETY: GlobalLock maps our allocation for the copy below.
        let ptr = unsafe { GlobalLock(memory) }.cast::<u8>();
        if ptr.is_null() {
            return Err(PlatformError::backend(windows::core::Error::from_thread()));
        }
        // SAFETY: ptr has bytes.len() writable bytes and cannot alias bytes.
        unsafe {
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), ptr, bytes.len());
        }
        // SAFETY: SetLastError and GlobalUnlock run consecutively on the allocation's owner thread.
        unsafe { SetLastError(ERROR_SUCCESS) };
        // SAFETY: memory is live and was locked exactly once for the copy above.
        if unsafe { GlobalUnlock(memory) }.is_err() {
            // SAFETY: Read immediately after GlobalUnlock before any other Win32 call.
            let error = unsafe { GetLastError() };
            if error != ERROR_SUCCESS {
                return Err(PlatformError::backend(windows::core::Error::from(error)));
            }
        }
        // SAFETY: The medium is unlocked; successful SetData transfers its ownership to data.
        unsafe { data.SetData(&format(kind), &medium.0, true) }.map_err(PlatformError::backend)?;
        std::mem::forget(medium);
    }
    let source: IDropSource = Source.into();
    let mut effect = DROPEFFECT_NONE;
    OUTBOUND.with(|outbound| outbound.set(true));
    // SAFETY: data and source remain live through the modal loop and OLE is initialized.
    let result = unsafe { DoDragDrop(&data, &source, DROPEFFECT_COPY, &mut effect) };
    OUTBOUND.with(|outbound| outbound.set(false));
    result.ok().map_err(PlatformError::backend)?;
    Ok(result == DRAGDROP_S_DROP && effect == DROPEFFECT_COPY)
}
