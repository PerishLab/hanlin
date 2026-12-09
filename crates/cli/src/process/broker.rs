use super::job::symbol;
use super::variant::{Text, Variant, check};
use std::ffi::c_void;
use std::io;
use std::mem::transmute;
use std::ptr::null_mut;

#[link(name = "ole32")]
unsafe extern "system" {
    fn CoInitializeEx(reserved: *mut c_void, mode: u32) -> i32;
    fn CoUninitialize();
}

type Create =
    unsafe extern "system" fn(*const Guid, *mut c_void, u32, *const Guid, *mut *mut c_void) -> i32;

type Blanket =
    unsafe extern "system" fn(*mut c_void, u32, u32, *mut u16, u32, u32, *mut c_void, u32) -> i32;

#[repr(C)]
struct Guid {
    time: u32,
    low: u16,
    high: u16,
    node: [u8; 8],
}

#[repr(C)]
struct Native<T> {
    table: *const T,
}

#[repr(C)]
struct Locate {
    query: *const c_void,
    add: *const c_void,
    release: unsafe extern "system" fn(*mut c_void) -> u32,
    connect: unsafe extern "system" fn(
        *mut c_void,
        *mut u16,
        *mut u16,
        *mut u16,
        *mut u16,
        i32,
        *mut u16,
        *mut c_void,
        *mut *mut Native<Serve>,
    ) -> i32,
}

#[repr(C)]
struct Serve {
    query: *const c_void,
    add: *const c_void,
    release: unsafe extern "system" fn(*mut c_void) -> u32,
    skip: [*const c_void; 3],
    object: unsafe extern "system" fn(
        *mut c_void,
        *mut u16,
        i32,
        *mut c_void,
        *mut *mut Native<Item>,
        *mut *mut c_void,
    ) -> i32,
    gap: [*const c_void; 17],
    exec: unsafe extern "system" fn(
        *mut c_void,
        *mut u16,
        *mut u16,
        i32,
        *mut c_void,
        *mut Native<Item>,
        *mut *mut Native<Item>,
        *mut *mut c_void,
    ) -> i32,
}

#[repr(C)]
struct Item {
    query: *const c_void,
    add: unsafe extern "system" fn(*mut c_void) -> u32,
    release: unsafe extern "system" fn(*mut c_void) -> u32,
    qual: *const c_void,
    get: unsafe extern "system" fn(
        *mut c_void,
        *const u16,
        i32,
        *mut Variant,
        *mut i32,
        *mut i32,
    ) -> i32,
    put: unsafe extern "system" fn(*mut c_void, *const u16, i32, *mut Variant, i32) -> i32,
    skip: [*const c_void; 9],
    spawn: unsafe extern "system" fn(*mut c_void, i32, *mut *mut Native<Item>) -> i32,
    gap: [*const c_void; 3],
    method: unsafe extern "system" fn(
        *mut c_void,
        *const u16,
        i32,
        *mut *mut Native<Item>,
        *mut *mut Native<Item>,
    ) -> i32,
}

pub struct Guard {
    owned: bool,
}

pub struct Locator {
    raw: *mut Native<Locate>,
}

pub struct Services {
    raw: *mut Native<Serve>,
}

pub struct Instance {
    raw: *mut Native<Item>,
}

fn terminated(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(Some(0)).collect()
}

fn require<T>(step: &str, status: i32, raw: *mut T) -> io::Result<*mut T> {
    check(step, status)?;
    if raw.is_null() {
        return Err(io::Error::other(format!("{step} returned null")));
    }
    Ok(raw)
}

impl Guard {
    pub fn enter() -> io::Result<Self> {
        const MULTI: u32 = 0;
        const CHANGED: i32 = 0x8001_0106u32 as i32;
        let status = unsafe { CoInitializeEx(null_mut(), MULTI) };
        if status == CHANGED {
            return Ok(Self { owned: false });
        }
        check("CoInitializeEx", status)?;
        Ok(Self { owned: true })
    }
}

impl Drop for Guard {
    fn drop(&mut self) {
        if self.owned {
            unsafe { CoUninitialize() };
        }
    }
}

impl Locator {
    pub fn create() -> io::Result<Self> {
        const CLASS: Guid = Guid {
            time: 0x4590_F811,
            low: 0x1D3A,
            high: 0x11D0,
            node: [0x89, 0x1F, 0x00, 0xAA, 0x00, 0x4B, 0x2E, 0x24],
        };
        const INTERFACE: Guid = Guid {
            time: 0xDC12_A687,
            low: 0x737F,
            high: 0x11CF,
            node: [0x88, 0x4D, 0x00, 0xAA, 0x00, 0x4B, 0x2E, 0x24],
        };
        let create: Create = unsafe { transmute(symbol(b"ole32.dll\0", b"CoCreateInstance\0")?) };
        let mut raw: *mut c_void = null_mut();
        let status = unsafe { create(&CLASS, null_mut(), 1, &INTERFACE, &mut raw) };
        Ok(Self {
            raw: require("CoCreateInstance", status, raw)?.cast(),
        })
    }

    pub fn connect(&self, namespace: &str) -> io::Result<Services> {
        let resource = Text::from(namespace)?;
        let mut raw: *mut Native<Serve> = null_mut();
        let status = unsafe {
            ((*(*self.raw).table).connect)(
                self.raw.cast(),
                resource.raw(),
                null_mut(),
                null_mut(),
                null_mut(),
                0,
                null_mut(),
                null_mut(),
                &mut raw,
            )
        };
        Ok(Services {
            raw: require("ConnectServer", status, raw)?,
        })
    }
}

impl Drop for Locator {
    fn drop(&mut self) {
        unsafe { ((*(*self.raw).table).release)(self.raw.cast()) };
    }
}

impl Services {
    pub fn blanket(&self) -> io::Result<()> {
        let set: Blanket = unsafe { transmute(symbol(b"ole32.dll\0", b"CoSetProxyBlanket\0")?) };
        let status = unsafe { set(self.raw.cast(), 10, 0, null_mut(), 3, 3, null_mut(), 0) };
        check("CoSetProxyBlanket", status)
    }

    pub fn object(&self, path: &str) -> io::Result<Instance> {
        let name = Text::from(path)?;
        let mut raw: *mut Native<Item> = null_mut();
        let status = unsafe {
            ((*(*self.raw).table).object)(
                self.raw.cast(),
                name.raw(),
                0,
                null_mut(),
                &mut raw,
                null_mut(),
            )
        };
        Ok(Instance {
            raw: require("GetObject", status, raw)?,
        })
    }

    pub fn exec(&self, path: &str, name: &str, params: &Instance) -> io::Result<Instance> {
        let class = Text::from(path)?;
        let method = Text::from(name)?;
        let mut raw: *mut Native<Item> = null_mut();
        let status = unsafe {
            ((*(*self.raw).table).exec)(
                self.raw.cast(),
                class.raw(),
                method.raw(),
                0,
                null_mut(),
                params.raw,
                &mut raw,
                null_mut(),
            )
        };
        Ok(Instance {
            raw: require("ExecMethod", status, raw)?,
        })
    }
}

impl Drop for Services {
    fn drop(&mut self) {
        unsafe { ((*(*self.raw).table).release)(self.raw.cast()) };
    }
}

impl Instance {
    pub fn spawn(&self) -> io::Result<Self> {
        let mut raw: *mut Native<Item> = null_mut();
        let status = unsafe { ((*(*self.raw).table).spawn)(self.raw.cast(), 0, &mut raw) };
        Ok(Self {
            raw: require("SpawnInstance", status, raw)?,
        })
    }

    pub fn method(&self, name: &str) -> io::Result<Self> {
        let wide = terminated(name);
        let mut raw: *mut Native<Item> = null_mut();
        let status = unsafe {
            ((*(*self.raw).table).method)(self.raw.cast(), wide.as_ptr(), 0, &mut raw, null_mut())
        };
        Ok(Self {
            raw: require("GetMethod", status, raw)?,
        })
    }

    pub fn put(&self, name: &str, mut value: Variant) -> io::Result<()> {
        let wide = terminated(name);
        let status =
            unsafe { ((*(*self.raw).table).put)(self.raw.cast(), wide.as_ptr(), 0, &mut value, 0) };
        check("Put", status)
    }

    pub fn get(&self, name: &str) -> io::Result<Variant> {
        let wide = terminated(name);
        let mut value = Variant::empty();
        let status = unsafe {
            ((*(*self.raw).table).get)(
                self.raw.cast(),
                wide.as_ptr(),
                0,
                &mut value,
                null_mut(),
                null_mut(),
            )
        };
        check("Get", status)?;
        Ok(value)
    }

    pub fn variant(&self) -> Variant {
        unsafe { ((*(*self.raw).table).add)(self.raw.cast()) };
        Variant::unknown(self.raw.cast())
    }
}

impl Drop for Instance {
    fn drop(&mut self) {
        unsafe { ((*(*self.raw).table).release)(self.raw.cast()) };
    }
}
