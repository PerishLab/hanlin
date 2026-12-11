use super::detach::build;
use std::ffi::{OsString, c_void};
use std::fs::File;
use std::io;
use std::mem::{size_of, transmute};
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, IntoRawHandle, OwnedHandle, RawHandle};
use std::path::Path;
use std::ptr::null;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetCurrentProcess() -> isize;
    fn GetModuleHandleA(name: *const u8) -> isize;
    fn GetProcAddress(module: isize, name: *const u8) -> *const c_void;
    fn SetStdHandle(kind: u32, handle: isize) -> i32;
    fn IsProcessInJob(process: isize, job: isize, result: *mut i32) -> i32;
}

type Create = unsafe extern "system" fn(
    *const u16,
    *mut u16,
    *const c_void,
    *const c_void,
    i32,
    u32,
    *const c_void,
    *const u16,
    *const Startup,
    *mut Child,
) -> i32;

#[derive(Default)]
#[repr(C)]
struct Startup {
    size: u32,
    reserved: *mut u16,
    desktop: *mut u16,
    title: *mut u16,
    x: u32,
    y: u32,
    width: u32,
    height: u32,
    columns: u32,
    rows: u32,
    fill: u32,
    flags: u32,
    show: u16,
    length: u16,
    data: *mut u8,
    stdin: RawHandle,
    stdout: RawHandle,
    stderr: RawHandle,
}

#[derive(Default)]
#[repr(C)]
struct Child {
    process: RawHandle,
    thread: RawHandle,
    ids: [u32; 2],
}

type Query = unsafe extern "system" fn(isize, u32, *mut c_void, u32, *mut u32) -> i32;

#[repr(C)]
struct Basic {
    user: i64,
    job: i64,
    flags: u32,
    low: usize,
    high: usize,
    active: u32,
    mask: usize,
    priority: u32,
    schedule: u32,
}

#[repr(C)]
struct Extended {
    basic: Basic,
    counters: [u64; 6],
    process: usize,
    memory: usize,
    peak: usize,
    total: usize,
}

impl Extended {
    fn zeroed() -> Self {
        Self {
            basic: Basic {
                user: 0,
                job: 0,
                flags: 0,
                low: 0,
                high: 0,
                active: 0,
                mask: 0,
                priority: 0,
                schedule: 0,
            },
            counters: [0; 6],
            process: 0,
            memory: 0,
            peak: 0,
            total: 0,
        }
    }
}

pub fn symbol(library: &[u8], name: &[u8]) -> io::Result<*const c_void> {
    let module = unsafe { GetModuleHandleA(library.as_ptr()) };
    if module == 0 {
        return Err(io::Error::last_os_error());
    }
    let address = unsafe { GetProcAddress(module, name.as_ptr()) };
    if address.is_null() {
        return Err(io::Error::last_os_error());
    }
    Ok(address)
}

pub fn spawn(exe: &Path, args: &[OsString], breakaway: bool) -> io::Result<()> {
    const GROUP: u32 = 0x0000_0200;
    const HIDDEN: u32 = 0x0800_0000;
    const BREAKAWAY: u32 = 0x0100_0000;
    let flags = GROUP | HIDDEN | if breakaway { BREAKAWAY } else { 0 };
    let mut command = build(exe, args);
    command.push(0);
    let application: Vec<u16> = exe.as_os_str().encode_wide().chain([0]).collect();
    let startup = Startup {
        size: size_of::<Startup>() as u32,
        ..Startup::default()
    };
    let mut child = Child::default();
    let address = symbol(b"kernel32.dll\0", b"CreateProcessW\0")?;
    let create = unsafe { transmute::<*const c_void, Create>(address) };
    let inherit = 0;
    let ok = unsafe {
        create(
            application.as_ptr(),
            command.as_mut_ptr(),
            null(),
            null(),
            inherit,
            flags,
            null(),
            null(),
            &startup,
            &mut child,
        )
    };
    if ok == 0 {
        return Err(io::Error::last_os_error());
    }
    unsafe {
        drop(OwnedHandle::from_raw_handle(child.process));
        drop(OwnedHandle::from_raw_handle(child.thread));
    }
    Ok(())
}

pub fn redirect(file: File) -> io::Result<()> {
    const ERROR: u32 = 0xFFFF_FFF4;
    let raw = file.as_raw_handle() as isize;
    let ok = unsafe { SetStdHandle(ERROR, raw) };
    if ok == 0 {
        return Err(io::Error::last_os_error());
    }
    let _ = file.into_raw_handle();
    Ok(())
}

pub enum Scope {
    Free,
    Nested,
    Kill,
}

impl Scope {
    pub fn label(self) -> &'static str {
        match self {
            Self::Free => "no job",
            Self::Nested => "restricted job blocked breakaway",
            Self::Kill => "kill-on-close job blocked breakaway",
        }
    }
}

pub fn inspect() -> Scope {
    const CLASS: u32 = 9;
    const KILL: u32 = 0x2000;
    let mut inside: i32 = 0;
    let ok = unsafe { IsProcessInJob(GetCurrentProcess(), 0, &mut inside) };
    if ok == 0 {
        return Scope::Nested;
    }
    if inside == 0 {
        return Scope::Free;
    }
    let Ok(address) = symbol(b"kernel32.dll\0", b"QueryInformationJobObject\0") else {
        return Scope::Nested;
    };
    let query: Query = unsafe { transmute(address) };
    let mut info = Extended::zeroed();
    let mut written: u32 = 0;
    let size = size_of::<Extended>() as u32;
    let queried = unsafe {
        query(
            0,
            CLASS,
            (&mut info as *mut Extended).cast::<c_void>(),
            size,
            &mut written,
        )
    };
    if queried == 0 {
        return Scope::Nested;
    }
    if (info.basic.flags & KILL) != 0 {
        Scope::Kill
    } else {
        Scope::Nested
    }
}

#[cfg(test)]
mod tests {
    use super::Extended;
    use std::mem::size_of;

    #[cfg(target_pointer_width = "64")]
    #[test]
    fn layout() {
        assert_eq!(size_of::<Extended>(), 144);
    }
}
