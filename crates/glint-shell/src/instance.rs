use std::time::Duration;

use windows::Win32::Foundation::{
    CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE, WAIT_OBJECT_0,
};
use windows::Win32::System::Threading::{
    CreateMutexW, INFINITE, OpenProcess, PROCESS_SYNCHRONIZE, PROCESS_TERMINATE, TerminateProcess,
    WaitForSingleObject,
};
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

/// Another process, watched until it ends.
#[derive(Debug)]
pub(crate) struct RunningProcess(HANDLE);

impl RunningProcess {
    /// `None` when there is no such process any more.
    pub(crate) fn open(pid: u32) -> Option<Self> {
        // SAFETY: the handle is closed on drop.
        unsafe { OpenProcess(PROCESS_SYNCHRONIZE | PROCESS_TERMINATE, false, pid) }
            .ok()
            .map(Self)
    }

    /// Returns once the process is gone, ending it if it outlasts `patience`.
    pub(crate) fn wait_or_end(&self, patience: Duration) -> Result<()> {
        let patience = u32::try_from(patience.as_millis()).unwrap_or(INFINITE);
        // SAFETY: waits on and ends the process behind a handle this value owns.
        unsafe {
            if WaitForSingleObject(self.0, patience) == WAIT_OBJECT_0 {
                return Ok(());
            }
            let ended = TerminateProcess(self.0, 1).context("TerminateProcess");
            if WaitForSingleObject(self.0, 5000) == WAIT_OBJECT_0 {
                return Ok(());
            }
            ended
        }
    }
}

impl Drop for RunningProcess {
    fn drop(&mut self) {
        // SAFETY: the handle is owned by this value.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::{Child, Command, Stdio};

    fn runs_for(seconds: u32) -> Child {
        Command::new("ping")
            .args(["127.0.0.1", "-n", &(seconds + 1).to_string()])
            .stdout(Stdio::null())
            .spawn()
            .unwrap()
    }

    #[test]
    fn a_process_that_quits_in_time_is_left_to_finish() {
        let mut child = runs_for(1);
        let process = RunningProcess::open(child.id()).unwrap();
        process.wait_or_end(Duration::from_secs(20)).unwrap();
        assert_eq!(child.try_wait().unwrap().unwrap().code(), Some(0));
    }

    #[test]
    fn a_process_that_hangs_is_ended() {
        let mut child = runs_for(60);
        let process = RunningProcess::open(child.id()).unwrap();
        process.wait_or_end(Duration::from_millis(200)).unwrap();
        assert_eq!(child.try_wait().unwrap().unwrap().code(), Some(1));
    }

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
