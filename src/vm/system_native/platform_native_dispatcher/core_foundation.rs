//! The natives of the file system of macOS that ask Core Foundation. They do what
//! `MacOSXNativeDispatcher.c` and `UTIFileTypeDetector.c` of the JDK do.

use crate::vm::error::Result;
use crate::vm::execution_engine::string_pool_helper::StringPoolHelper;
use crate::vm::heap::heap::HEAP;
use crate::vm::system_native::string::get_utf8_string_by_ref;
use std::ffi::c_void;
use std::ptr::null;

type CFStringRef = *const c_void;
type CFMutableStringRef = *mut c_void;

#[repr(C)]
struct CFRange {
    location: isize,
    length: isize,
}

#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    fn CFStringCreateMutable(allocator: *const c_void, max_length: isize) -> CFMutableStringRef;
    fn CFStringAppendCharacters(string: CFMutableStringRef, chars: *const u16, count: isize);
    fn CFStringNormalize(string: CFMutableStringRef, form: isize);
    fn CFStringGetLength(string: CFStringRef) -> isize;
    fn CFStringGetCharacters(string: CFStringRef, range: CFRange, buffer: *mut u16);
    fn CFRelease(object: *const c_void);
}

#[link(name = "CoreServices", kind = "framework")]
extern "C" {
    static kUTTagClassFilenameExtension: CFStringRef;
    static kUTTagClassMIMEType: CFStringRef;
    fn UTTypeCreatePreferredIdentifierForTag(
        tag_class: CFStringRef,
        tag: CFStringRef,
        conforming_to: CFStringRef,
    ) -> CFStringRef;
    fn UTTypeCopyPreferredTagWithClass(uti: CFStringRef, tag_class: CFStringRef) -> CFStringRef;
}

/// A string of Core Foundation that this holds, and gives back when it goes.
struct CFString(CFStringRef);

impl CFString {
    /// The string that a function made, or `None` if it made none.
    fn made(string: CFStringRef) -> Option<Self> {
        (!string.is_null()).then(|| Self(string))
    }

    /// The characters `chars` in the form `form`, or as they are.
    fn new(chars: &[u16], form: Option<i32>) -> Option<Self> {
        // SAFETY: the string that was made can change, and the characters are as many as the call
        // gets.
        unsafe {
            let string = CFStringCreateMutable(null(), 0);
            let made = Self::made(string)?;
            CFStringAppendCharacters(string, chars.as_ptr(), chars.len() as isize);
            if let Some(form) = form {
                CFStringNormalize(string, form as isize);
            }
            Some(made)
        }
    }

    fn chars(&self) -> Vec<u16> {
        // SAFETY: the buffer has room for all the characters.
        unsafe {
            let length = CFStringGetLength(self.0);
            let mut chars = vec![0; length as usize];
            let all = CFRange {
                location: 0,
                length,
            };
            CFStringGetCharacters(self.0, all, chars.as_mut_ptr());
            chars
        }
    }
}

impl Drop for CFString {
    fn drop(&mut self) {
        // SAFETY: the string is this one's to give back.
        unsafe { CFRelease(self.0) };
    }
}

/// `sun.nio.fs.MacOSXNativeDispatcher.normalizepath([CI)[C` (JDK 25)
///
/// The name of a file in a normal form of Unicode: `form` is the number of Core Foundation for it.
/// The file system has the letter `é` as `e` and an accent, Java has it as one character.
pub(crate) fn normalizepath(path_ref: i32, form: i32) -> Result<i32> {
    let path = HEAP
        .get_entire_array_bytes(path_ref)?
        .chunks_exact(2)
        .map(|char| u16::from_ne_bytes([char[0], char[1]]))
        .collect::<Vec<_>>();
    let normal = CFString::new(&path, Some(form)).map_or(path, |path| path.chars());
    let normal = normal.into_iter().map(i32::from).collect::<Vec<_>>();
    Ok(HEAP.create_array_with_values("[C", &normal))
}

/// `sun.nio.fs.UTIFileTypeDetector.probe0(Ljava/lang/String;)Ljava/lang/String;`
///
/// The type of the content of the files with an extension, as `text/html`, or null for an
/// extension that the system does not know.
pub(crate) fn probe0(_this: i32, extension_ref: i32) -> Result<i32> {
    if extension_ref == 0 {
        return Ok(0);
    }
    match content_type_of(&get_utf8_string_by_ref(extension_ref)?) {
        Some(content_type) => StringPoolHelper::create_string(&content_type),
        None => Ok(0),
    }
}

fn content_type_of(extension: &str) -> Option<String> {
    let extension = CFString::new(&extension.encode_utf16().collect::<Vec<_>>(), None)?;
    // SAFETY: the strings are there for as long as the calls take.
    let content_type = unsafe {
        let uti = CFString::made(UTTypeCreatePreferredIdentifierForTag(
            kUTTagClassFilenameExtension,
            extension.0,
            null(),
        ))?;
        CFString::made(UTTypeCopyPreferredTagWithClass(uti.0, kUTTagClassMIMEType))?
    };
    Some(String::from_utf16_lossy(&content_type.chars()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn should_give_a_name_in_a_normal_form() {
        let normal = |text: &str, form| {
            let chars = text.encode_utf16().collect::<Vec<_>>();
            String::from_utf16(&CFString::new(&chars, Some(form)).unwrap().chars()).unwrap()
        };
        let (composed, decomposed) = ("caf\u{e9}", "cafe\u{301}");
        assert_eq!(normal(composed, 0), decomposed);
        assert_eq!(normal(decomposed, 2), composed);
        assert_eq!(normal("plain", 2), "plain");
    }

    #[test]
    fn should_know_the_type_of_the_content_by_the_extension() {
        assert_eq!(content_type_of("html").as_deref(), Some("text/html"));
        assert_eq!(content_type_of("png").as_deref(), Some("image/png"));
        assert_eq!(content_type_of("of no program"), None);
    }
}
