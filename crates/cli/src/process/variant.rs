use std::ffi::{OsStr, c_void};
use std::io;
use std::os::windows::ffi::OsStrExt;
use std::ptr::null_mut;

#[link(name = "oleaut32")]
unsafe extern "system" {
    fn SysAllocStringLen(source: *const u16, length: u32) -> *mut u16;
    fn SysFreeString(text: *mut u16);
    fn SafeArrayCreate(kind: u16, dims: u32, bounds: *mut Bound) -> *mut c_void;
    fn SafeArrayPutElement(array: *mut c_void, index: *mut i32, value: *mut c_void) -> i32;
    fn VariantClear(value: *mut Variant) -> i32;
}

#[repr(C)]
struct Bound {
    count: u32,
    lower: i32,
}

#[repr(C)]
union Payload {
    signed: i32,
    unsigned: u32,
    wide: u64,
    pointer: *mut c_void,
    pair: [*mut c_void; 2],
}

#[repr(C)]
pub struct Variant {
    tag: u16,
    pad: [u16; 3],
    data: Payload,
}

pub struct Text {
    raw: *mut u16,
}

pub fn check(step: &str, status: i32) -> io::Result<()> {
    if status < 0 {
        return Err(io::Error::other(format!(
            "{step} failed: 0x{:08x}",
            status as u32
        )));
    }
    Ok(())
}

impl Text {
    pub fn wide(units: &[u16]) -> io::Result<Self> {
        let len =
            u32::try_from(units.len()).map_err(|_| io::Error::other("wide string too large"))?;
        let raw = unsafe { SysAllocStringLen(units.as_ptr(), len) };
        if raw.is_null() {
            return Err(io::Error::other("SysAllocStringLen failed"));
        }
        Ok(Self { raw })
    }

    pub fn from(text: &str) -> io::Result<Self> {
        let units: Vec<u16> = text.encode_utf16().collect();
        Self::wide(&units)
    }

    pub fn raw(&self) -> *mut u16 {
        self.raw
    }

    fn into(mut self) -> *mut u16 {
        let raw = self.raw;
        self.raw = null_mut();
        raw
    }
}

impl Drop for Text {
    fn drop(&mut self) {
        if !self.raw.is_null() {
            unsafe {
                SysFreeString(self.raw);
            }
        }
    }
}

impl Variant {
    pub fn empty() -> Self {
        Self {
            tag: 0,
            pad: [0; 3],
            data: Payload {
                pair: [null_mut(); 2],
            },
        }
    }

    pub fn number(value: i32) -> Self {
        const SIGNED: u16 = 3;
        let mut variant = Self::empty();
        variant.tag = SIGNED;
        variant.data.signed = value;
        variant
    }

    pub fn wide(units: &[u16]) -> io::Result<Self> {
        const TEXT: u16 = 8;
        let text = Text::wide(units)?;
        let mut variant = Self::empty();
        variant.tag = TEXT;
        variant.data.pointer = text.into().cast();
        Ok(variant)
    }

    pub fn text(value: &OsStr) -> io::Result<Self> {
        let units: Vec<u16> = value.encode_wide().collect();
        Self::wide(&units)
    }

    pub fn array(entries: &[Vec<u16>]) -> io::Result<Self> {
        const TEXT: u16 = 8;
        const ARRAY: u16 = 0x2000;
        let count = u32::try_from(entries.len())
            .map_err(|_| io::Error::other("environment array too large"))?;
        let mut bound = Bound { count, lower: 0 };
        let list = unsafe { SafeArrayCreate(TEXT, 1, &mut bound) };
        if list.is_null() {
            return Err(io::Error::other("SafeArrayCreate failed"));
        }
        let mut variant = Self::empty();
        variant.tag = ARRAY | TEXT;
        variant.data.pointer = list;
        for (pos, entry) in entries.iter().enumerate() {
            let item = Text::wide(entry)?;
            let mut index = pos as i32;
            let status = unsafe { SafeArrayPutElement(list, &mut index, item.raw().cast()) };
            check("SafeArrayPutElement", status)?;
        }
        Ok(variant)
    }

    pub fn unknown(raw: *mut c_void) -> Self {
        const UNKNOWN: u16 = 13;
        let mut variant = Self::empty();
        variant.tag = UNKNOWN;
        variant.data.pointer = raw;
        variant
    }

    pub fn code(&self) -> io::Result<u32> {
        const SIGNED: u16 = 3;
        const UNSIGNED: u16 = 19;
        match self.tag {
            SIGNED => {
                let value = unsafe { self.data.signed };
                u32::try_from(value)
                    .map_err(|_| io::Error::other(format!("negative wmi return: {value}")))
            }
            UNSIGNED => Ok(unsafe { self.data.unsigned }),
            other => Err(io::Error::other(format!(
                "unexpected wmi return type: {other}"
            ))),
        }
    }
}

impl Drop for Variant {
    fn drop(&mut self) {
        unsafe {
            let _ = VariantClear(self);
        }
    }
}
