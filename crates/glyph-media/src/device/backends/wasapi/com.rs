use windows::Win32::Foundation::RPC_E_CHANGED_MODE;
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED};

use crate::error::{MediaError, Result};

/// RAII guard for thread-local COM initialization.
/// Calls `CoInitializeEx(None, COINIT_MULTITHREADED)` on creation and `CoUninitialize()` on drop.
pub struct ComGuard;

impl ComGuard {
    pub fn new() -> Result<Self> {
        unsafe {
            let hr = CoInitializeEx(None, COINIT_MULTITHREADED);
            // S_OK, S_FALSE (already initialized on this thread), or RPC_E_CHANGED_MODE are acceptable
            if hr.is_ok() || hr == RPC_E_CHANGED_MODE {
                Ok(Self)
            } else {
                Err(MediaError::Other(format!(
                    "WASAPI CoInitializeEx failed: 0x{:08X}",
                    hr.0
                )))
            }
        }
    }
}

impl Drop for ComGuard {
    fn drop(&mut self) {
        unsafe {
            CoUninitialize();
        }
    }
}
