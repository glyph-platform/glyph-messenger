use windows::Win32::Foundation::RPC_E_CHANGED_MODE;
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize};

use crate::error::{MediaError, Result};

/// RAII guard for thread-local COM initialization.
/// Calls `CoInitializeEx(None, COINIT_MULTITHREADED)` on creation and `CoUninitialize()` on drop.
pub struct ComGuard {
    should_uninitialize: bool,
}

impl ComGuard {
    pub fn new() -> Result<Self> {
        unsafe {
            let hr = CoInitializeEx(None, COINIT_MULTITHREADED);
            // S_OK and S_FALSE both increment COM's per-thread initialization
            // count and must be paired with CoUninitialize. RPC_E_CHANGED_MODE
            // means this call did not initialize COM and must not be uninitialized.
            if hr.is_ok() {
                Ok(Self { should_uninitialize: true })
            } else if hr == RPC_E_CHANGED_MODE {
                Ok(Self { should_uninitialize: false })
            } else {
                Err(MediaError::Other(format!("WASAPI CoInitializeEx failed: 0x{:08X}", hr.0)))
            }
        }
    }
}

impl Drop for ComGuard {
    fn drop(&mut self) {
        if self.should_uninitialize {
            unsafe {
                CoUninitialize();
            }
        }
    }
}
