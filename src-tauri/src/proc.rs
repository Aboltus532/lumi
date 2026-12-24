//! Child processes that never outlive Lumi: each one lives in its own Windows job object.

use std::process::Stdio;
use tokio::process::{Child, Command};

#[cfg(windows)]
mod job {
    use windows::Win32::{
        Foundation::{CloseHandle, HANDLE},
        System::JobObjects::*,
    };

    /// Closing the job (including when Lumi crashes) kills every process inside it.
    pub struct Job(HANDLE);
    unsafe impl Send for Job {}
    unsafe impl Sync for Job {}

    impl Job {
        pub fn containing(process: *mut std::ffi::c_void) -> windows::core::Result<Self> {
            unsafe {
                let job = Self(CreateJobObjectW(None, None)?);
                let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
                info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
                SetInformationJobObject(
                    job.0,
                    JobObjectExtendedLimitInformation,
                    &info as *const _ as *const _,
                    std::mem::size_of_val(&info) as u32,
                )?;
                AssignProcessToJobObject(job.0, HANDLE(process))?;
                Ok(job)
            }
        }
    }

    impl Drop for Job {
        fn drop(&mut self) {
            unsafe {
                let _ = CloseHandle(self.0);
            }
        }
    }
}

pub struct Process {
    pub child: Child,
    #[cfg(windows)]
    _job: Option<job::Job>,
}

/// Starts a hidden process with all three pipes connected.
pub fn spawn(mut cmd: Command) -> std::io::Result<Process> {
    cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).kill_on_drop(true);
    hide_window(&mut cmd);
    let child = cmd.spawn()?;
    #[cfg(windows)]
    let _job = child.raw_handle().and_then(|h| job::Job::containing(h).ok());
    Ok(Process {
        child,
        #[cfg(windows)]
        _job,
    })
}

pub fn hide_window(cmd: &mut Command) {
    #[cfg(windows)]
    cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    #[cfg(not(windows))]
    let _ = cmd;
}
