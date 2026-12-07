// SPDX-License-Identifier: Apache-2.0
//! Interrupting a console program on Windows as Ctrl+C at its console would.
//!
//! Windows has no signals to send another process. A console program gets
//! Ctrl+C as a console event, which a process can raise only on a console it
//! is attached to. So this process leaves its own console (if any), attaches
//! to the target's, raises the event there, and goes back. The event also
//! reaches this process while it is attached: a handler swallows that one.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Once, PoisonError};
use std::time::Duration;

use windows_sys::Win32::System::Console::{
    ATTACH_PARENT_PROCESS, AttachConsole, CTRL_C_EVENT, FreeConsole, GenerateConsoleCtrlEvent,
    SetConsoleCtrlHandler,
};
use windows_sys::core::BOOL;

/// Whether a Ctrl+C this process raised may still arrive here.
static RAISING: AtomicBool = AtomicBool::new(false);
/// One process at a time: this process has one console.
static CONSOLE: Mutex<()> = Mutex::new(());
static HANDLER: Once = Once::new();
/// How long the event takes to reach this process: Windows calls the
/// handler on a thread of its own.
const DELIVERY: Duration = Duration::from_millis(250);

/// Swallows the Ctrl+C this process raised; any other goes on to the
/// default handler.
unsafe extern "system" fn swallow(event: u32) -> BOOL {
    BOOL::from(event == CTRL_C_EVENT && RAISING.load(Ordering::SeqCst))
}

/// Raises Ctrl+C on the console of process `pid`, which every process on
/// that console receives. The process must have been started with a console
/// of its own (`CREATE_NO_WINDOW` gives it one without a window).
///
/// # Errors
///
/// Fails when the process has no console this process can attach to.
pub fn interrupt_console(pid: u32) -> Result<(), String> {
    let _one = CONSOLE.lock().unwrap_or_else(PoisonError::into_inner);
    HANDLER.call_once(|| {
        // SAFETY: `swallow` is a plain function that lives as long as the
        // process and only reads an atomic.
        unsafe {
            SetConsoleCtrlHandler(Some(swallow), 1);
        }
    });
    RAISING.store(true, Ordering::SeqCst);
    // SAFETY: FreeConsole has no preconditions; it fails harmlessly when
    // this process has no console (a GUI program).
    let had_console = unsafe { FreeConsole() } != 0;
    // SAFETY: AttachConsole takes a process id and has no other
    // preconditions.
    let attached = unsafe { AttachConsole(pid) } != 0;
    let result = if attached {
        // SAFETY: this process is attached to a console; group 0 is every
        // process on it.
        let raised = unsafe { GenerateConsoleCtrlEvent(CTRL_C_EVENT, 0) } != 0;
        let error = std::io::Error::last_os_error();
        std::thread::sleep(DELIVERY);
        // SAFETY: as above.
        unsafe {
            FreeConsole();
        }
        if raised {
            Ok(())
        } else {
            Err(format!("Ctrl+C was not raised: {error}"))
        }
    } else {
        Err(format!(
            "no console to interrupt: {}",
            std::io::Error::last_os_error()
        ))
    };
    if had_console {
        // SAFETY: AttachConsole takes a process id and has no other
        // preconditions; the parent may have gone, which is harmless.
        unsafe {
            AttachConsole(ATTACH_PARENT_PROCESS);
        }
    }
    RAISING.store(false, Ordering::SeqCst);
    result
}
