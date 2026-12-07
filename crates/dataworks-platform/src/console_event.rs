// SPDX-License-Identifier: Apache-2.0
//! Interrupting a console program on Windows as Ctrl+Break at its console
//! would.
//!
//! Windows has no signals to send another process. A console program gets
//! Ctrl+Break as a console event, which a process can raise only on a console
//! it is attached to. So this process leaves its own console (if any),
//! attaches to the target's, raises the event for the target's process
//! group there, and goes back. The event goes to that group alone: this
//! process, not in it, does not receive it.

use std::sync::{Mutex, PoisonError};

use windows_sys::Win32::System::Console::{
    ATTACH_PARENT_PROCESS, AttachConsole, CTRL_BREAK_EVENT, FreeConsole, GenerateConsoleCtrlEvent,
};

/// One at a time: this process has one console.
static CONSOLE: Mutex<()> = Mutex::new(());

/// Raises Ctrl+Break for process group `group` on the console of process
/// `on`, one of its members. The group's leader must have been started with
/// `CREATE_NEW_PROCESS_GROUP` and a console of its own (`CREATE_NO_WINDOW`
/// gives it one without a window); `group` is its process id.
///
/// # Errors
///
/// Fails when `on` has no console this process can attach to.
pub fn interrupt_console(on: u32, group: u32) -> Result<(), String> {
    let _one = CONSOLE.lock().unwrap_or_else(PoisonError::into_inner);
    // SAFETY: FreeConsole has no preconditions; it fails harmlessly when
    // this process has no console (a windowed program).
    let had_console = unsafe { FreeConsole() } != 0;
    // SAFETY: AttachConsole takes a process id and has no other
    // preconditions.
    let attached = unsafe { AttachConsole(on) } != 0;
    let result = if attached {
        // SAFETY: this process is attached to a console; the event goes to
        // the processes of `group` on it.
        let raised = unsafe { GenerateConsoleCtrlEvent(CTRL_BREAK_EVENT, group) } != 0;
        let error = std::io::Error::last_os_error();
        // SAFETY: as above.
        unsafe {
            FreeConsole();
        }
        if raised {
            Ok(())
        } else {
            Err(format!("Ctrl+Break was not raised: {error}"))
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
    result
}
