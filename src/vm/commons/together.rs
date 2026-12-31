//! Work that some threads do together, each with a part of it.

/// Has `work` done by this thread and by others that are started for it, `threads` in all at the
/// most, and returns what each of them returned, that of this thread first. `work` is to take
/// parts of what there is to do until none is left: it can be done by any number of threads, and is
/// done by fewer if the system has no more to give. A panic of one of them is one of this thread.
pub(crate) fn together<R: Send>(threads: usize, work: impl Fn() -> R + Sync) -> Vec<R> {
    std::thread::scope(|scope| {
        let helpers: Vec<_> = (1..threads)
            .map_while(|_| {
                let helper = std::thread::Builder::new().name("a helper of the VM".to_string());
                helper.spawn_scoped(scope, &work).ok()
            })
            .collect();
        let mut returned = vec![work()];
        for helper in helpers {
            match helper.join() {
                Ok(by_it) => returned.push(by_it),
                Err(panic) => std::panic::resume_unwind(panic),
            }
        }
        returned
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[test]
    fn should_do_each_part_once_with_any_number_of_threads() {
        for threads in [0, 1, 2, 8] {
            let next = AtomicUsize::new(0);
            let parts = together(threads, || {
                let mut parts = Vec::new();
                loop {
                    match next.fetch_add(1, Ordering::Relaxed) {
                        part if part < 1_000 => parts.push(part),
                        _ => return parts,
                    }
                }
            });
            assert_eq!(parts.len(), threads.max(1));
            let mut parts = parts.concat();
            parts.sort_unstable();
            assert_eq!(parts, (0..1_000).collect::<Vec<_>>());
        }
    }

    #[test]
    #[should_panic(expected = "a part that fails")]
    fn should_panic_where_a_helper_does() {
        let first = std::thread::current().id();
        together(2, || {
            assert_eq!(std::thread::current().id(), first, "a part that fails");
        });
    }
}
