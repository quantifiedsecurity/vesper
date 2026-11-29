//! Keep the launcher and everything it starts in one Windows job.
use std::{
    ffi::c_void,
    io,
    mem::size_of,
    ptr,
    sync::atomic::{AtomicPtr, Ordering},
};

const CTRL_C_EVENT: u32 = 0;
const CTRL_BREAK_EVENT: u32 = 1;
const STATUS_CONTROL_C_EXIT: u32 = 0xc000_013a;
const JOB_OBJECT_EXTENDED_LIMIT_INFORMATION: i32 = 9;
const JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE: u32 = 0x0000_2000;
const TRUE: i32 = 1;
const FALSE: i32 = 0;

type Handle = *mut c_void;

#[derive(Default)]
#[repr(C)]
struct BasicLimits {
    per_process_time: i64,
    per_job_time: i64,
    limit_flags: u32,
    min_working_set: usize,
    max_working_set: usize,
    active_process_limit: u32,
    affinity: usize,
    priority_class: u32,
    scheduling_class: u32,
}

#[derive(Default)]
#[repr(C)]
struct IoCounters {
    read_operations: u64,
    write_operations: u64,
    other_operations: u64,
    read_bytes: u64,
    write_bytes: u64,
    other_bytes: u64,
}

#[derive(Default)]
#[repr(C)]
struct ExtendedLimits {
    basic: BasicLimits,
    io: IoCounters,
    process_memory: usize,
    job_memory: usize,
    peak_process_memory: usize,
    peak_job_memory: usize,
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CreateJobObjectW(security: *const c_void, name: *const u16) -> Handle;
    fn SetInformationJobObject(job: Handle, kind: i32, info: *const c_void, length: u32) -> i32;
    fn AssignProcessToJobObject(job: Handle, process: Handle) -> i32;
    fn TerminateJobObject(job: Handle, exit_code: u32) -> i32;
    fn GetCurrentProcess() -> Handle;
    fn CloseHandle(handle: Handle) -> i32;
    fn SetConsoleCtrlHandler(handler: extern "system" fn(u32) -> i32, add: i32) -> i32;
}

static LAUNCH_JOB: AtomicPtr<c_void> = AtomicPtr::new(ptr::null_mut());

extern "system" fn console_control(event: u32) -> i32 {
    if !matches!(event, CTRL_C_EVENT | CTRL_BREAK_EVENT) {
        return FALSE;
    }
    let job = LAUNCH_JOB.load(Ordering::Acquire);
    if job.is_null() {
        return FALSE;
    }
    // The launcher holds this handle until process exit and never passes it
    // to children. The job contains the launcher and its descendants only.
    unsafe { TerminateJobObject(job, STATUS_CONTROL_C_EXIT) }
}

pub(crate) fn guard_process_tree() -> io::Result<()> {
    let limits = ExtendedLimits {
        basic: BasicLimits {
            limit_flags: JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
            ..BasicLimits::default()
        },
        ..ExtendedLimits::default()
    };
    // Attach the launcher first. Every later child joins the job as part of
    // creation, including subprocesses started by a JIT script.
    unsafe {
        let job = CreateJobObjectW(ptr::null(), ptr::null());
        if job.is_null() {
            return Err(io::Error::last_os_error());
        }
        let configured = SetInformationJobObject(
            job,
            JOB_OBJECT_EXTENDED_LIMIT_INFORMATION,
            ptr::from_ref(&limits).cast(),
            size_of::<ExtendedLimits>() as u32,
        );
        if configured == FALSE || AssignProcessToJobObject(job, GetCurrentProcess()) == FALSE {
            let error = io::Error::last_os_error();
            CloseHandle(job);
            return Err(error);
        }
        // Windows closes the sole handle when the launcher exits. Closing it
        // from Rust would terminate the launcher before returning its status.
        LAUNCH_JOB.store(job, Ordering::Release);
        if SetConsoleCtrlHandler(console_control, TRUE) == FALSE {
            return Err(io::Error::last_os_error());
        }
    }
    Ok(())
}
