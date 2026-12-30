use crate::vm::error::Result;

/// `sun.nio.ch.IOUtil.initIDs()V`
pub(crate) fn init_ids() -> Result<()> {
    // todo: implement me
    Ok(())
}

/// `sun.nio.ch.IOUtil.iovMax()I`
pub(crate) fn iov_max() -> Result<i32> {
    #[cfg(not(any(unix, windows)))]
    compile_error!("Unsupported platform");

    #[cfg(unix)]
    {
        use nix::libc::{sysconf, _SC_IOV_MAX};

        let result = unsafe { sysconf(_SC_IOV_MAX) };
        let max = if result == -1 { 16 } else { result as i32 };
        Ok(max)
    }

    #[cfg(windows)]
    Ok(16)
}

/// `sun.nio.ch.IOUtil.writevMax()J`
pub(crate) fn writev_max() -> Result<i64> {
    #[cfg(not(any(unix, windows)))]
    compile_error!("Unsupported platform");

    #[cfg(unix)]
    {
        Ok(i32::MAX as i64)
    }

    #[cfg(windows)]
    {
        Ok(i64::MAX)
    }
}

/// What `sun.nio.ch.IOUtil` does with a file descriptor on a Unix, for the sockets and pipes
/// of channels and selectors.
#[cfg(unix)]
pub(crate) mod unix {
    use crate::vm::error::Result;
    use crate::vm::exception::pending_helpers::set_pending_io_exception;
    use crate::vm::heap::heap::HEAP;
    use crate::vm::helper::get_handle;
    use crate::vm::system_native::net::unix::{counted, message_of};
    use nix::errno::Errno;
    use nix::libc;

    /// `sun.nio.ch.IOUtil.fdVal(Ljava/io/FileDescriptor;)I`
    pub(crate) fn fd_val(fd_ref: i32) -> Result<i32> {
        get_handle(fd_ref)
    }

    /// `sun.nio.ch.IOUtil.setfdVal(Ljava/io/FileDescriptor;I)V`
    pub(crate) fn setfd_val(fd_ref: i32, value: i32) -> Result<()> {
        HEAP.set_object_field_value(fd_ref, "java/io/FileDescriptor", "fd", vec![value])
    }

    /// `sun.nio.ch.IOUtil.configureBlocking(Ljava/io/FileDescriptor;Z)V`
    ///
    /// Has a read or a write of the file descriptor wait for what it needs, or return at once
    /// with nothing done.
    pub(crate) fn configure_blocking(fd_ref: i32, blocking: bool) -> Result<()> {
        if set_blocking(get_handle(fd_ref)?, blocking).is_err() {
            return throw_io_exception("Configure blocking failed");
        }
        Ok(())
    }

    /// `sun.nio.ch.IOUtil.makePipe(Z)J`
    ///
    /// Makes a pipe, and returns the file descriptor to read it by in the high half of the
    /// `long` and the one to write it by in the low half.
    pub(crate) fn make_pipe(blocking: bool) -> Result<i64> {
        let mut ends = [0; 2];
        // SAFETY: the system writes two file descriptors.
        if unsafe { libc::pipe(ends.as_mut_ptr()) } < 0 {
            throw_io_exception("Pipe failed")?;
            return Ok(0);
        }
        if !blocking && ends.iter().any(|&end| set_blocking(end, false).is_err()) {
            throw_io_exception("Configure blocking failed")?;
            // SAFETY: the two ends that were made above, which nothing else has.
            unsafe {
                libc::close(ends[0]);
                libc::close(ends[1]);
            }
            return Ok(0);
        }
        Ok(both_ends(ends[0], ends[1]))
    }

    /// `sun.nio.ch.IOUtil.write1(IB)I`: writes one byte.
    pub(crate) fn write1(fd: i32, byte: i8) -> Result<i32> {
        // SAFETY: one byte is read of `byte`.
        let count = unsafe { libc::write(fd, (&raw const byte).cast(), 1) };
        Ok(counted(count, Errno::last_raw(), false)? as i32)
    }

    /// `sun.nio.ch.IOUtil.drain(I)Z`
    ///
    /// Reads all that a file descriptor that does not wait has, and tells whether there was
    /// anything.
    pub(crate) fn drain(fd: i32) -> Result<bool> {
        let mut bytes = [0u8; 16];
        let mut any = false;
        loop {
            // SAFETY: the buffer is writable for the length that is given.
            let count = unsafe { libc::read(fd, bytes.as_mut_ptr().cast(), bytes.len()) };
            let errno = Errno::last_raw();
            if count < 0 && errno != libc::EAGAIN && errno != libc::EWOULDBLOCK {
                set_pending_io_exception(&message_of(errno).unwrap_or_else(|| "Drain".into()))?;
                return Ok(false);
            }
            any |= count > 0;
            if count != bytes.len() as isize {
                return Ok(any);
            }
        }
    }

    /// `sun.nio.ch.IOUtil.drain1(I)I`: reads one byte, and returns how many it read.
    pub(crate) fn drain1(fd: i32) -> Result<i32> {
        let mut byte = 0u8;
        // SAFETY: one byte is written to `byte`.
        let count = unsafe { libc::read(fd, (&raw mut byte).cast(), 1) };
        let errno = Errno::last_raw();
        match count {
            count if count >= 0 => Ok(count as i32),
            _ if errno == libc::EAGAIN || errno == libc::EWOULDBLOCK => Ok(0),
            // nothing of the end of a stream here: the JDK asks for a count
            _ => Ok(counted(count, errno, false)? as i32),
        }
    }

    /// `sun.nio.ch.IOUtil.fdLimit()I`: how many file descriptors the process can have.
    pub(crate) fn fd_limit() -> Result<i32> {
        let mut limit = libc::rlimit {
            rlim_cur: 0,
            rlim_max: 0,
        };
        // SAFETY: the system writes one `rlimit`.
        if unsafe { libc::getrlimit(libc::RLIMIT_NOFILE, &mut limit) } < 0 {
            throw_io_exception("getrlimit failed")?;
            return Ok(0);
        }
        Ok(as_an_int(limit.rlim_max, libc::RLIM_INFINITY))
    }

    /// A limit of the system as an `int`: the largest `int` for no limit, and for a limit
    /// that is more than an `int` has.
    fn as_an_int(limit: libc::rlim_t, no_limit: libc::rlim_t) -> i32 {
        match limit == no_limit {
            true => i32::MAX,
            false => i32::try_from(limit).unwrap_or(i32::MAX),
        }
    }

    /// The two file descriptors of a pipe as [`make_pipe`] returns them.
    fn both_ends(to_read: i32, to_write: i32) -> i64 {
        (i64::from(to_read) << 32) | i64::from(to_write as u32)
    }

    fn set_blocking(fd: i32, blocking: bool) -> std::result::Result<(), ()> {
        // SAFETY: the calls take numbers.
        unsafe {
            let flags = libc::fcntl(fd, libc::F_GETFL);
            if flags < 0 {
                return Err(());
            }
            let wanted = match blocking {
                true => flags & !libc::O_NONBLOCK,
                false => flags | libc::O_NONBLOCK,
            };
            match wanted == flags || libc::fcntl(fd, libc::F_SETFL, wanted) >= 0 {
                true => Ok(()),
                false => Err(()),
            }
        }
    }

    /// Throws an `IOException` with the message of the last error of the system, or with
    /// `what` where the system has none.
    fn throw_io_exception(what: &str) -> Result<()> {
        let message = message_of(Errno::last_raw()).unwrap_or_else(|| what.to_string());
        set_pending_io_exception(&message)
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn should_give_both_ends_of_a_pipe_in_one_long() {
            assert_eq!(both_ends(7, 9), 0x0000_0007_0000_0009);
            // the JDK takes the halves apart by a shift and by a cast to `int`
            let ends = both_ends(1234, 5678);
            assert_eq!(((ends >> 32) as i32, ends as i32), (1234, 5678));
        }

        #[test]
        fn should_tell_a_limit_of_the_system_as_an_int() {
            assert_eq!(as_an_int(1024, libc::RLIM_INFINITY), 1024);
            assert_eq!(
                as_an_int(libc::RLIM_INFINITY, libc::RLIM_INFINITY),
                i32::MAX
            );
            assert_eq!(as_an_int(1 << 40, libc::RLIM_INFINITY), i32::MAX);
        }

        #[test]
        fn should_write_a_byte_to_a_pipe_that_does_not_wait_and_drain_it() {
            let ends = make_pipe(false).unwrap();
            let (to_read, to_write) = ((ends >> 32) as i32, ends as i32);
            // nothing is there, and nothing waits for it
            assert!(!drain(to_read).unwrap());
            assert_eq!(drain1(to_read).unwrap(), 0);
            for _ in 0..40 {
                assert_eq!(write1(to_write, 1).unwrap(), 1);
            }
            assert_eq!(drain1(to_read).unwrap(), 1);
            assert!(drain(to_read).unwrap());
            assert!(!drain(to_read).unwrap());
            // SAFETY: the two ends that this test made.
            unsafe {
                libc::close(to_read);
                libc::close(to_write);
            }
        }
    }
}
