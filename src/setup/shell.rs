use super::{tr, wide, Path, Result};
use windows::Win32::{
    Foundation::{E_ABORT, HWND},
    System::Com::{CoCreateInstance, CoTaskMemFree, CLSCTX_INPROC_SERVER},
    UI::Shell::*,
};
use windows_core::{implement, Ref, Result as ComResult, HRESULT, PCWSTR};

pub fn folder(owner: windows_sys::Win32::Foundation::HWND) -> Result<Option<String>> {
    unsafe {
        let picker: IFileOpenDialog =
            CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
        picker.SetOptions(
            picker.GetOptions()? | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM | FOS_DONTADDTORECENT,
        )?;
        if let Err(err) = picker.Show(Some(HWND(owner))) {
            if err.code() == HRESULT::from_win32(1223) {
                return Ok(None);
            }
            return Err(err.into());
        }
        let path = picker.GetResult()?.GetDisplayName(SIGDN_FILESYSPATH)?;
        let s = path.to_string();
        CoTaskMemFree(Some(path.as_ptr().cast()));
        Ok(Some(s?))
    }
}

#[implement(IFileOperationProgressSink)]
struct RecycleOnly;

type Item<'a> = Ref<'a, IShellItem>;

// The Shell can downgrade to permanent deletion for a full or disabled bin.
// Refuse those operations before the item is touched.
#[allow(non_snake_case)]
impl IFileOperationProgressSink_Impl for RecycleOnly_Impl {
    fn PreDeleteItem(&self, flags: u32, _: Item<'_>) -> ComResult<()> {
        if flags & TSF_DELETE_RECYCLE_IF_POSSIBLE.0 as u32 == 0 {
            return Err(E_ABORT.into());
        }
        Ok(())
    }
    fn PostDeleteItem(&self, _: u32, _: Item<'_>, hr: HRESULT, _: Item<'_>) -> ComResult<()> {
        hr.ok()
    }
    fn StartOperations(&self) -> ComResult<()> {
        Ok(())
    }
    fn FinishOperations(&self, hr: HRESULT) -> ComResult<()> {
        hr.ok()
    }
    fn ResetTimer(&self) -> ComResult<()> {
        Ok(())
    }
    fn PauseTimer(&self) -> ComResult<()> {
        Ok(())
    }
    fn ResumeTimer(&self) -> ComResult<()> {
        Ok(())
    }
    fn UpdateProgress(&self, _: u32, _: u32) -> ComResult<()> {
        Ok(())
    }
    fn PreRenameItem(&self, _: u32, _: Item<'_>, _: &PCWSTR) -> ComResult<()> {
        Ok(())
    }
    fn PostRenameItem(
        &self,
        _: u32,
        _: Item<'_>,
        _: &PCWSTR,
        _: HRESULT,
        _: Item<'_>,
    ) -> ComResult<()> {
        Ok(())
    }
    fn PreMoveItem(&self, _: u32, _: Item<'_>, _: Item<'_>, _: &PCWSTR) -> ComResult<()> {
        Ok(())
    }
    fn PostMoveItem(
        &self,
        _: u32,
        _: Item<'_>,
        _: Item<'_>,
        _: &PCWSTR,
        _: HRESULT,
        _: Item<'_>,
    ) -> ComResult<()> {
        Ok(())
    }
    fn PreCopyItem(&self, _: u32, _: Item<'_>, _: Item<'_>, _: &PCWSTR) -> ComResult<()> {
        Ok(())
    }
    fn PostCopyItem(
        &self,
        _: u32,
        _: Item<'_>,
        _: Item<'_>,
        _: &PCWSTR,
        _: HRESULT,
        _: Item<'_>,
    ) -> ComResult<()> {
        Ok(())
    }
    fn PreNewItem(&self, _: u32, _: Item<'_>, _: &PCWSTR) -> ComResult<()> {
        Ok(())
    }
    fn PostNewItem(
        &self,
        _: u32,
        _: Item<'_>,
        _: &PCWSTR,
        _: &PCWSTR,
        _: u32,
        _: HRESULT,
        _: Item<'_>,
    ) -> ComResult<()> {
        Ok(())
    }
}

pub fn recycle(path: &Path) -> Result<()> {
    unsafe {
        let op: IFileOperation = CoCreateInstance(&FileOperation, None, CLSCTX_INPROC_SERVER)?;
        let item: IShellItem = SHCreateItemFromParsingName(PCWSTR(wide(path).as_ptr()), None)?;
        op.SetOperationFlags(
            FOFX_RECYCLEONDELETE
                | FOFX_EARLYFAILURE
                | FOF_NO_UI
                | FOF_WANTNUKEWARNING
                | FOF_NO_CONNECTED_ELEMENTS
                | FOF_NORECURSEREPARSE,
        )?;
        let guard: IFileOperationProgressSink = RecycleOnly.into();
        op.DeleteItem(&item, &guard)?;
        op.PerformOperations()?;
        if op.GetAnyOperationsAborted()?.as_bool() || path.try_exists()? {
            return Err(tr(
                "回收站不可用或文件被占用，已停止清理。",
                "Recycle Bin unavailable or file in use. Cleanup stopped.",
            )
            .into());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn recycle_required() {
        let guard: IFileOperationProgressSink = RecycleOnly.into();
        unsafe {
            assert!(guard.PreDeleteItem(0, None).is_err());
            assert!(guard
                .PreDeleteItem(TSF_DELETE_RECYCLE_IF_POSSIBLE.0 as u32, None)
                .is_ok());
        }
    }
}
