use windows::Win32::Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE};
use windows::Win32::System::Threading::CreateMutexW;
use windows::core::HSTRING;

use crate::{Result, Win32Context};

/// Proof that this process is the only one running under a name; released on drop.
#[derive(Debug)]
pub struct SingleInstance(HANDLE);

impl SingleInstance {
    /// Claims `name` for this sign-in session. `None` when another process holds it.
    pub fn claim(name: &str) -> Result<Option<Self>> {
        let name = HSTRING::from(format!(r"Local\{name}"));
        // SAFETY: creates or opens a named mutex; the handle is closed on drop or right here.
        unsafe {
            let handle = CreateMutexW(None, false, &name).context("CreateMutexW")?;
            if GetLastError() == ERROR_ALREADY_EXISTS {
                let _ = CloseHandle(handle);
                return Ok(None);
            }
            Ok(Some(Self(handle)))
        }
    }
}

impl Drop for SingleInstance {
    fn drop(&mut self) {
        // SAFETY: the handle is owned by this value.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_second_claim_fails_until_the_first_is_released() {
        let name = format!("GlintTest-{}", std::process::id());
        let first = SingleInstance::claim(&name)
            .unwrap()
            .expect("first claim wins");
        assert!(SingleInstance::claim(&name).unwrap().is_none());
        drop(first);
        assert!(SingleInstance::claim(&name).unwrap().is_some());
    }
}
