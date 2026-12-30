//! Windows-only process containment. The shared core remains unsafe-free.
#![cfg(windows)]

use std::{
    io,
    os::windows::{
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
        process::CommandExt,
    },
    process::{Child, Command},
};
use windows_sys::Win32::{
    Foundation::{HANDLE, INVALID_HANDLE_VALUE},
    System::{
        Diagnostics::ToolHelp::{
            CreateToolhelp32Snapshot, TH32CS_SNAPTHREAD, THREADENTRY32, Thread32First, Thread32Next,
        },
        JobObjects::{
            AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
            JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
            SetInformationJobObject,
        },
        Threading::{
            CREATE_NO_WINDOW, CREATE_SUSPENDED, GetProcessIdOfThread, OpenThread, ResumeThread,
            THREAD_QUERY_LIMITED_INFORMATION, THREAD_SUSPEND_RESUME,
        },
    },
};

/// No handle inheritance: only this owner can keep the job alive.
pub struct Job(OwnedHandle);

impl Job {
    /// Start the worker suspended, assign it to a kill-on-close job, and
    /// resume its initial thread. No Python/venv launcher can race assignment.
    pub fn spawn(cmd: &mut Command) -> io::Result<(Self, Child)> {
        // SAFETY: null attributes/name request a private non-inheritable job.
        let raw = unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) };
        let job = Self(owned(raw)?);
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        // SAFETY: pointer to initialized limits struct; API copies its bytes.
        if unsafe {
            SetInformationJobObject(
                job.handle(),
                JobObjectExtendedLimitInformation,
                (&limits as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
                std::mem::size_of_val(&limits) as u32,
            )
        } == 0
        {
            return Err(io::Error::last_os_error());
        }

        let mut child = cmd
            .creation_flags(CREATE_NO_WINDOW | CREATE_SUSPENDED)
            .spawn()?;
        // SAFETY: both handles are live, owned by job and child respectively.
        let start =
            if unsafe { AssignProcessToJobObject(job.handle(), child.as_raw_handle().cast()) } == 0
            {
                Err(io::Error::last_os_error())
            } else {
                resume_initial_thread(child.id())
            };
        if let Err(error) = start {
            drop(job);
            let _ = child.kill();
            let _ = child.wait();
            return Err(error);
        }
        Ok((job, child))
    }
    fn handle(&self) -> HANDLE {
        self.0.as_raw_handle().cast()
    }
}

fn owned(raw: HANDLE) -> io::Result<OwnedHandle> {
    if raw.is_null() || raw == INVALID_HANDLE_VALUE {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: caller supplies a newly obtained, valid handle from Win32 API;
    // OwnedHandle now closes it exactly once.
    Ok(unsafe { OwnedHandle::from_raw_handle(raw.cast()) })
}

fn resume_initial_thread(pid: u32) -> io::Result<()> {
    // SAFETY: TH32CS_SNAPTHREAD requests a snapshot of all threads.
    let snapshot = owned(unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0) })?;
    let mut entry = THREADENTRY32 {
        dwSize: std::mem::size_of::<THREADENTRY32>() as u32,
        ..Default::default()
    };
    let handle = snapshot.as_raw_handle().cast();
    // SAFETY: entry is writable and initialized with correct size.
    let mut found = unsafe { Thread32First(handle, &mut entry) };
    if found == 0 {
        return Err(io::Error::last_os_error());
    }
    let mut tid = None;
    while found != 0 {
        if entry.th32OwnerProcessID == pid && tid.replace(entry.th32ThreadID).is_some() {
            return Err(io::Error::other(
                "suspended worker has multiple initial threads",
            ));
        }
        entry.dwSize = std::mem::size_of::<THREADENTRY32>() as u32;
        // SAFETY: snapshot and entry remain valid.
        found = unsafe { Thread32Next(handle, &mut entry) };
    }
    let tid = tid.ok_or_else(|| io::Error::other("suspended worker initial thread not found"))?;
    // SAFETY: OpenThread returns a new handle for the enumerated thread.
    let thread = owned(unsafe {
        OpenThread(
            THREAD_SUSPEND_RESUME | THREAD_QUERY_LIMITED_INFORMATION,
            0,
            tid,
        )
    })?;
    // SAFETY: owned handle is live. Confirm PID before resuming.
    if unsafe { GetProcessIdOfThread(thread.as_raw_handle().cast()) } != pid {
        return Err(io::Error::other(
            "suspended worker thread ownership changed",
        ));
    }
    // SAFETY: process was created suspended; this is its sole initial thread.
    let previous = unsafe { ResumeThread(thread.as_raw_handle().cast()) };
    if previous != 1 {
        return Err(if previous == u32::MAX {
            io::Error::last_os_error()
        } else {
            io::Error::other("unexpected initial thread suspend count")
        });
    }
    Ok(())
}
