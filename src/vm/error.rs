use crate::vm::error::ErrorKind::{
    ClassFile, ConstantPool, Execution, Io, JniExceptionAlreadyPending, Native, OutOfMemory,
    StackOverflow, UncaughtException,
};
use iana_time_zone::GetTimezoneError;
use jdescriptor::DescriptorError;
use jimage_rs::error::JImageError;
use miniz_oxide::MZError;
use num_enum::TryFromPrimitiveError;
use rand::rngs::SysError;
use std::array::TryFromSliceError;
use std::env::VarError;
use std::error::Error as StdError;
use std::ffi::{NulError, OsString};
use std::fmt::{Debug, Display, Formatter};
use std::num::TryFromIntError;
use std::string::{FromUtf16Error, FromUtf8Error};
use std::sync::PoisonError;
use std::time::SystemTimeError;
use std::{io, result};

pub type Result<T> = result::Result<T, Error>;

#[derive(Debug)]
pub struct Error(Box<ErrorKind>);

impl Error {
    pub(crate) fn new(error_kind: ErrorKind) -> Self {
        Self(Box::new(error_kind))
    }

    pub(crate) fn new_constant_pool(descr: &str) -> Self {
        Self::new(ConstantPool(String::from(descr)))
    }

    pub(crate) fn new_execution(descr: &str) -> Self {
        Self::new(Execution(String::from(descr)))
    }

    pub(crate) fn new_native(descr: &str) -> Error {
        Self::new(Native(String::from(descr)))
    }

    pub(crate) fn uncaught_exception(throwable_ref: i32) -> Error {
        Self::new(UncaughtException(throwable_ref))
    }

    pub(crate) fn stack_overflow() -> Error {
        Self::new(StackOverflow)
    }

    pub(crate) fn out_of_memory(message: &'static str) -> Error {
        Self::new(OutOfMemory(message))
    }

    pub fn kind(&self) -> &ErrorKind {
        &self.0
    }

    pub fn into_kind(self) -> ErrorKind {
        *self.0
    }

    /// Returns `true` if the error represents an unhandled Java exception.
    pub fn is_uncaught_exception(&self) -> bool {
        matches!(*self.0, UncaughtException(_))
    }

    /// Returns `true` if the error is a call the thread had no stack left for, which is yet to be
    /// raised as a `StackOverflowError`.
    pub fn is_stack_overflow(&self) -> bool {
        matches!(*self.0, StackOverflow)
    }

    /// If the error is an allocation the heap had no room for, which is yet to be raised as an
    /// `OutOfMemoryError`, returns the message of that error.
    pub fn out_of_memory_message(&self) -> Option<&'static str> {
        match *self.0 {
            OutOfMemory(message) => Some(message),
            _ => None,
        }
    }

    /// If this error represents an uncaught Java exception, return the throwable heap reference.
    pub fn throwable_ref(&self) -> Option<i32> {
        match *self.0 {
            UncaughtException(r) => Some(r),
            _ => None,
        }
    }
}

impl Display for Error {
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        match &*self.0 {
            Io(err) => write!(f, "I/O Error: {err}"),
            ClassFile(err) => write!(f, "ClassFile Error: {err}"),
            ConstantPool(descr) => write!(f, "ConstantPool Error: {descr}"),
            Execution(descr) => write!(f, "Execution Error: {descr}"),
            Native(descr) => write!(f, "Native Call Error: {descr}"),
            UncaughtException(throwable_ref) => {
                write!(f, "Uncaught Exception (throwable_ref={throwable_ref})")
            }
            JniExceptionAlreadyPending(throwable_ref) => write!(
                f,
                "JNI already has a pending exception (existing throwable_ref={throwable_ref}"
            ),
            StackOverflow => write!(f, "Stack Overflow: no stack left for the frame of a call"),
            OutOfMemory(message) => write!(f, "Out Of Memory: {message}"),

            ErrorKind::__Nonexhaustive => unreachable!(),
        }
    }
}

impl From<io::Error> for Error {
    fn from(error: io::Error) -> Self {
        Error::new(Io(error))
    }
}

impl From<jclassmodel::Error> for Error {
    fn from(error: jclassmodel::Error) -> Self {
        let message = match StdError::source(&error) {
            Some(source) => format!("{}: {source}", error.message()),
            None => error.message().to_string(),
        };

        match error.kind() {
            jclassmodel::ErrorKind::ClassFile => Error::new(ClassFile(message)),
            jclassmodel::ErrorKind::ConstantPool => Error::new(ConstantPool(message)),
            _ => Error::new_execution(&message),
        }
    }
}

impl From<SystemTimeError> for Error {
    fn from(error: SystemTimeError) -> Self {
        Error::new_execution(&format!("SystemTimeError: {error}"))
    }
}

impl From<FromUtf8Error> for Error {
    fn from(error: FromUtf8Error) -> Self {
        Error::new_execution(&format!("FromUtf8Error: {error}"))
    }
}

impl From<FromUtf16Error> for Error {
    fn from(error: FromUtf16Error) -> Self {
        Error::new_execution(&format!("FromUtf16Error: {error}"))
    }
}

impl From<DescriptorError> for Error {
    fn from(error: DescriptorError) -> Self {
        Error::new_execution(&format!("DescriptorError: {error}"))
    }
}

impl From<JImageError> for Error {
    fn from(error: JImageError) -> Self {
        Error::new_execution(&format!("JImageError: {error}"))
    }
}

impl From<serde_json::Error> for Error {
    fn from(error: serde_json::Error) -> Self {
        Error::new_execution(&format!("serde_json::Error: {error}"))
    }
}

impl<T> From<PoisonError<T>> for Error {
    fn from(error: PoisonError<T>) -> Self {
        Error::new_execution(&format!("PoisonError: {error}"))
    }
}

impl<T: num_enum::TryFromPrimitive> From<TryFromPrimitiveError<T>> for Error {
    fn from(value: TryFromPrimitiveError<T>) -> Self {
        Error::new_execution(&format!("TryFromPrimitiveError: {value}"))
    }
}

impl From<OsString> for Error {
    fn from(value: OsString) -> Self {
        Error::new_execution(&format!(
            "Failed to convert OsString value {value:?} to String"
        ))
    }
}

impl From<SysError> for Error {
    fn from(value: SysError) -> Self {
        Error::new_execution(&format!("SysError: {value}"))
    }
}

impl From<TryFromIntError> for Error {
    fn from(value: TryFromIntError) -> Self {
        Error::new_execution(&format!("TryFromIntError: {value}"))
    }
}

impl From<NulError> for Error {
    fn from(value: NulError) -> Self {
        Error::new_execution(&format!("NulError: {value}"))
    }
}

impl From<MZError> for Error {
    fn from(error: MZError) -> Self {
        Error::new_execution(&format!("MZError: {error:?}"))
    }
}

impl From<TryFromSliceError> for Error {
    fn from(error: TryFromSliceError) -> Self {
        Error::new_execution(&format!("TryFromSliceError: {error}"))
    }
}

impl From<GetTimezoneError> for Error {
    fn from(error: GetTimezoneError) -> Self {
        Error::new_execution(&format!("GetTimezoneError: {error}"))
    }
}

impl From<whoami::Error> for Error {
    fn from(error: whoami::Error) -> Self {
        Error::new_execution(&format!("whoami::Error: {error}"))
    }
}

impl From<VarError> for Error {
    fn from(error: VarError) -> Self {
        Error::new_execution(&format!("VarError: {error}"))
    }
}

impl StdError for Error {}

#[derive(Debug)]
pub enum ErrorKind {
    Io(io::Error),
    ClassFile(String),
    ConstantPool(String),
    Execution(String),
    Native(String),
    UncaughtException(i32),
    JniExceptionAlreadyPending(i32),
    /// A call the thread had no stack left for, before its `StackOverflowError` is made: that
    /// takes Java code, which cannot run where the frame was refused.
    StackOverflow,
    /// An allocation the heap had no room for, before its `OutOfMemoryError` is made, which says
    /// the message: that takes Java code, which cannot run where the allocation was refused.
    OutOfMemory(&'static str),

    #[doc(hidden)]
    __Nonexhaustive,
}
