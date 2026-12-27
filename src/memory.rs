//! Reading and writing the running game from outside. No code is put into it.

use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE};
use windows_sys::Win32::System::Diagnostics::Debug::{ReadProcessMemory, WriteProcessMemory};
use windows_sys::Win32::System::Diagnostics::ToolHelp::*;
use windows_sys::Win32::System::Threading::*;

#[link(name = "ntdll")]
unsafe extern "system" {
    fn NtQueryInformationThread(thread: HANDLE, class: i32, into: *mut u64, size: u32, got: *mut u32) -> i32;
}

pub struct Process {
    handle: HANDLE,
}

impl Drop for Process {
    fn drop(&mut self) {
        // SAFETY: opened by `open` and closed only here.
        unsafe { CloseHandle(self.handle) };
    }
}

/// The running game, if it is running.
pub fn running() -> Option<u32> {
    // SAFETY: the entry is as large as it says, and the handle is closed.
    unsafe {
        let list = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if list == INVALID_HANDLE_VALUE {
            return None;
        }
        let mut entry: PROCESSENTRY32W = std::mem::zeroed();
        entry.dwSize = size_of::<PROCESSENTRY32W>() as u32;
        let mut more = Process32FirstW(list, &mut entry);
        let mut found = None;
        while more != 0 && found.is_none() {
            let name = String::from_utf16_lossy(&entry.szExeFile).to_lowercase();
            if name.starts_with("dro_client64.exe") {
                found = Some(entry.th32ProcessID);
            }
            more = Process32NextW(list, &mut entry);
        }
        CloseHandle(list);
        found
    }
}

impl Process {
    pub fn open(id: u32, write: bool) -> Result<Self, String> {
        let mut access = PROCESS_QUERY_INFORMATION | PROCESS_VM_READ;
        if write {
            access |= PROCESS_VM_WRITE | PROCESS_VM_OPERATION;
        }
        // SAFETY: no pointers are passed.
        let handle = unsafe { OpenProcess(access, 0, id) };
        if handle.is_null() {
            return Err("Windows did not let Music Camera open the game.".to_owned());
        }
        Ok(Self { handle })
    }

    /// Fills as much of `buffer` as can be read from `address`.
    fn read(&self, address: usize, buffer: &mut [u8]) -> usize {
        let mut got = 0;
        // SAFETY: the buffer is as long as the length given.
        let ok = unsafe { ReadProcessMemory(self.handle, address as _, buffer.as_mut_ptr().cast(), buffer.len(), &mut got) };
        // A failed read can leave anything in the count.
        if ok == 0 { 0 } else { got.min(buffer.len()) }
    }

    /// Whether that run of the game is over.
    pub fn ended(&self) -> bool {
        let mut code = 0;
        // SAFETY: the handle is open.
        let known = unsafe { GetExitCodeProcess(self.handle, &mut code) };
        known == 0 || code != 259 // still active
    }

    pub fn write(&self, address: usize, data: &[u8]) -> Result<(), String> {
        let mut done = 0;
        // SAFETY: the data is as long as the length given.
        let ok = unsafe { WriteProcessMemory(self.handle, address as _, data.as_ptr().cast(), data.len(), &mut done) };
        if ok == 0 || done != data.len() {
            return Err("The game's memory could not be changed.".to_owned());
        }
        Ok(())
    }

    /// `length` bytes from `address`, or fewer where the memory ends.
    pub fn bytes(&self, address: usize, length: usize) -> Vec<u8> {
        let mut data = vec![0; length];
        let got = self.read(address, &mut data);
        data.truncate(got);
        data
    }

    /// The game's program as it sits in memory, and where it starts.
    pub fn image(&self, id: u32) -> Option<(usize, Vec<u8>)> {
        let (base, size) = module(id)?;
        // Page by page, as some of it may not be readable.
        let mut image = vec![0; size];
        for at in (0..size).step_by(0x1000) {
            let end = (at + 0x1000).min(size);
            self.read(base + at, &mut image[at..end]);
        }
        Some((base, image))
    }
}

pub fn u32_at(game: &Process, address: usize) -> Option<u32> {
    Some(u32::from_le_bytes(game.bytes(address, 4).try_into().ok()?))
}

/// A pointer that leads somewhere.
pub fn follow(game: &Process, address: usize) -> Option<usize> {
    let pointer = u64::from_le_bytes(game.bytes(address, 8).try_into().ok()?);
    usize::try_from(pointer).ok().filter(|&p| p > 0xffff)
}

/// Where a running program starts, and how large it is.
fn module(id: u32) -> Option<(usize, usize)> {
    // SAFETY: the entry is as large as it says, and the handle is closed.
    unsafe {
        let list = CreateToolhelp32Snapshot(TH32CS_SNAPMODULE, id);
        if list == INVALID_HANDLE_VALUE {
            return None;
        }
        let mut entry: MODULEENTRY32W = std::mem::zeroed();
        entry.dwSize = size_of::<MODULEENTRY32W>() as u32;
        let found = Module32FirstW(list, &mut entry) != 0;
        CloseHandle(list);
        found.then_some((entry.modBaseAddr as usize, entry.modBaseSize as usize))
    }
}

pub fn base(id: u32) -> Option<usize> {
    module(id).map(|m| m.0)
}

/// Where the number of the program's per-thread storage is, from its header.
fn thread_index(game: &Process, id: u32) -> Option<usize> {
    let base = base(id)?;
    let header = base + u32_at(game, base + 60)? as usize;
    let directory = base + u32_at(game, header + 24 + 112 + 9 * 8)? as usize;
    follow(game, directory + 16)
}

fn threads(id: u32) -> Vec<u32> {
    let mut found = Vec::new();
    // SAFETY: as above.
    unsafe {
        let list = CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0);
        if list == INVALID_HANDLE_VALUE {
            return found;
        }
        let mut entry: THREADENTRY32 = std::mem::zeroed();
        entry.dwSize = size_of::<THREADENTRY32>() as u32;
        let mut more = Thread32First(list, &mut entry);
        while more != 0 {
            if entry.th32OwnerProcessID == id {
                found.push(entry.th32ThreadID);
            }
            more = Thread32Next(list, &mut entry);
        }
        CloseHandle(list);
    }
    found
}

/// Where each thread of the game keeps what is its own.
pub fn own_memory(game: &Process, id: u32) -> Vec<usize> {
    let Some(index) = thread_index(game, id).and_then(|at| u32_at(game, at)) else { return Vec::new() };
    let own = |thread| {
        let mut about = [0u64; 6];
        // SAFETY: the room is as large as the size given, and the handle is closed.
        let got = unsafe {
            let handle = OpenThread(THREAD_QUERY_INFORMATION, 0, thread);
            if handle.is_null() {
                return None;
            }
            let got = NtQueryInformationThread(handle, 0, about.as_mut_ptr(), 48, std::ptr::null_mut());
            CloseHandle(handle);
            got
        };
        let block = (got == 0 && about[1] != 0).then_some(about[1] as usize)?;
        follow(game, follow(game, block + 0x58)? + 8 * index as usize)
    };
    threads(id).into_iter().filter_map(own).collect()
}
