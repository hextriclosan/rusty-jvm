//! The dump of the threads as text: what every thread does at one moment, in the form of HotSpot,
//! which people and other tools read.

use crate::vm::heap::heap::HEAP;
use crate::vm::jit;
use crate::vm::method_area::known_field::KnownField;
use crate::vm::method_area::loaded_classes::CLASSES;
use crate::vm::os_thread::OsThread;
use crate::vm::stack::stack_frames_util::{FramePlace, StackElement};
use crate::vm::system_native::management::threads::{in_circles, state_and_lock};
use crate::vm::system_native::stack_trace_element::module_and_version_of;
use crate::vm::system_native::string::get_utf8_string_by_ref;
use crate::vm::threads::thread_status;
use crate::vm::{monitor, safepoint, threads};
use std::collections::HashMap;
use std::fmt::Write;

static ID_OF_A_THREAD: KnownField = KnownField::new("java/lang/Thread", "tid");
static NAME_OF_A_THREAD: KnownField = KnownField::new("java/lang/Thread", "name");
static HOLDER_OF_A_THREAD: KnownField = KnownField::new("java/lang/Thread", "holder");
static PRIORITY_OF_A_HOLDER: KnownField =
    KnownField::new("java/lang/Thread$FieldHolder", "priority");

/// What was seen of a thread while the world was stopped. It has no reference that is followed
/// later: the objects can go as soon as the world runs again.
struct Seen {
    thread_ref: i32,
    id: i64,
    name: String,
    is_daemon: bool,
    priority: i32,
    os_thread: Option<OsThread>,
    state: i32,
    /// What the thread waits for, and how.
    awaited: Option<(Object, Awaits)>,
    /// The thread that owns what the thread waits for, 0 for none.
    owner_ref: i32,
    /// The newest first.
    frames: Vec<FramePlace>,
    /// The monitors that the thread holds, each with the index of its frame in `frames`.
    monitors: Vec<(usize, Object)>,
}

/// How a thread waits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Awaits {
    /// It is to enter the monitor.
    ToEnter,
    /// It is in `Object.wait`.
    ANotification,
    /// It is in `LockSupport.park`.
    AnUnpark,
}

/// An object as the dump names it: `<0x000000000000002a> (a java.lang.Object)`.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Object {
    reference: i32,
    class: String,
}

impl Object {
    fn of(reference: i32) -> Self {
        let class = HEAP.get_instance_name(reference).unwrap_or_default();
        Self {
            reference,
            class: class.replace('/', "."),
        }
    }
}

impl std::fmt::Display for Object {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "<{:#018x}> (a {})", self.reference, self.class)
    }
}

/// The dump of all threads. The calling thread runs in the world, and needs no `java.lang.Thread`:
/// nothing here runs Java.
pub(super) fn thread_dump() -> String {
    let mut seen = safepoint::look_at_the_threads(look_at);
    seen.sort_unstable_by_key(|thread| thread.id);

    let info = if jit::on() {
        "mixed mode"
    } else {
        "interpreted mode"
    };
    let mut dump = String::new();
    if let Some(time) = local_time() {
        let _ = writeln!(dump, "{time}");
    }
    let (name, version) = (env!("CARGO_PKG_NAME"), env!("CARGO_PKG_VERSION"));
    let _ = writeln!(dump, "Full thread dump {name} ({version} {info}):\n");
    for thread in &seen {
        write_thread(&mut dump, thread);
        dump.push('\n');
    }
    write_deadlocks(&mut dump, &seen);
    dump
}

/// Looks at the thread `thread_ref` while the world is stopped.
fn look_at(thread_ref: i32, mut frames: Vec<FramePlace>, monitors: Vec<(usize, i32)>) -> Seen {
    let holder_ref = HOLDER_OF_A_THREAD.reference(thread_ref).unwrap_or(0);
    let (state, lock) = state_and_lock(thread_ref).unwrap_or_default();
    let awaits = match monitor::awaited_by(thread_ref) {
        Some(awaited) if awaited.to_enter => Awaits::ToEnter,
        Some(_) => Awaits::ANotification,
        None => Awaits::AnUnpark,
    };
    frames.reverse();
    let newest = frames.len().saturating_sub(1);
    let held = monitors.into_iter().rev();
    let held = held.map(|(frame, monitor)| (newest - frame, monitor));
    // a frame has noted a monitor already that it is still to enter
    let held = held.filter(|(_, monitor)| {
        awaits != Awaits::ToEnter
            || *monitor != lock.object_ref
            || monitor::owner_of(*monitor) == Some(thread_ref)
    });
    Seen {
        thread_ref,
        id: ID_OF_A_THREAD.long(thread_ref).unwrap_or(0),
        name: NAME_OF_A_THREAD
            .reference(thread_ref)
            .and_then(get_utf8_string_by_ref)
            .unwrap_or_default(),
        is_daemon: threads::is_daemon(thread_ref).unwrap_or(false),
        priority: match holder_ref {
            0 => 0,
            holder_ref => PRIORITY_OF_A_HOLDER.int(holder_ref).unwrap_or(0),
        },
        os_thread: threads::os_thread_of(thread_ref),
        state,
        awaited: (lock.object_ref != 0).then(|| (Object::of(lock.object_ref), awaits)),
        owner_ref: lock.owner_ref,
        monitors: held
            .map(|(depth, monitor)| (depth, Object::of(monitor)))
            .collect(),
        frames,
    }
}

fn write_thread(dump: &mut String, thread: &Seen) {
    let _ = write!(dump, "\"{}\" #{}", thread.name, thread.id);
    if let Some(os_thread) = thread.os_thread {
        let _ = write!(dump, " [{}]", os_thread.id());
    }
    if thread.is_daemon {
        dump.push_str(" daemon");
    }
    let _ = write!(dump, " prio={}", thread.priority);
    if let Some(time) = thread.os_thread.and_then(OsThread::cpu_time) {
        let _ = write!(dump, " cpu={:.2}ms", time.total.as_secs_f64() * 1000.0);
    }
    let _ = write!(dump, " tid={:#018x}", thread.thread_ref);
    if let Some(os_thread) = thread.os_thread {
        let _ = write!(dump, " nid={}", os_thread.id());
    }
    let newest = thread.frames.first().map(|place| StackElement::at(*place));
    let method = newest.map_or("", |newest| name_of(newest.method().method_name()));
    let (state, how, does) = state_of(thread.state, &thread.awaited, method);
    let _ = writeln!(dump, " {does}\n   java.lang.Thread.State: {state}{how}");
    write_stack(dump, thread);
}

/// What the dump says of a thread that is in the state `state`, waits for `awaited`, and whose
/// newest frame is of the method `method`: the state by its name, what it waits by, and the words
/// for what it does.
fn state_of(
    state: i32,
    awaited: &Option<(Object, Awaits)>,
    method: &str,
) -> (&'static str, &'static str, &'static str) {
    let how = match awaited {
        Some((_, Awaits::AnUnpark)) => " (parking)",
        Some(_) => " (on object monitor)",
        None if method.contains("park") => " (parking)",
        None if method.contains("sleep") => " (sleeping)",
        None => "",
    };
    let does = match how {
        " (on object monitor)" if state == thread_status::BLOCKED => "waiting for monitor entry",
        " (on object monitor)" => "in Object.wait()",
        _ => "waiting on condition",
    };
    match state {
        thread_status::NEW => ("NEW", "", "runnable"),
        thread_status::BLOCKED => (
            "BLOCKED",
            " (on object monitor)",
            "waiting for monitor entry",
        ),
        thread_status::WAITING => ("WAITING", how, does),
        thread_status::TIMED_WAITING => ("TIMED_WAITING", how, does),
        thread_status::TERMINATED => ("TERMINATED", "", "runnable"),
        _ => ("RUNNABLE", "", "runnable"),
    }
}

/// The name of a method without its descriptor.
fn name_of(method: &str) -> &str {
    method.split(':').next().unwrap_or_default()
}

fn write_stack(dump: &mut String, thread: &Seen) {
    for (depth, place) in thread.frames.iter().enumerate() {
        let _ = writeln!(dump, "\tat {}", frame_line(StackElement::at(*place)));
        if let (0, Some((object, awaits))) = (depth, &thread.awaited) {
            let what = match awaits {
                Awaits::ToEnter => "waiting to lock",
                Awaits::ANotification => "waiting on",
                Awaits::AnUnpark => "parking to wait for ",
            };
            let _ = writeln!(dump, "\t- {what} {object}");
        }
        for (_, object) in thread.monitors.iter().filter(|(at, _)| *at == depth) {
            let _ = writeln!(dump, "\t- locked {object}");
        }
    }
}

/// A frame as the dump has it: `java.lang.Thread.sleep(java.base@26.0.2/Thread.java:582)`.
fn frame_line(frame: StackElement) -> String {
    let class_name = frame.method().class_name();
    let class = CLASSES.get(class_name).ok();
    let module = module_and_version_of(class_name).unwrap_or_default();
    let module = match module {
        Some((name, Some(version))) => format!("{name}@{version}/"),
        Some((name, None)) => format!("{name}/"),
        None => String::new(),
    };
    let source = class.as_ref().and_then(|class| class.source_file().clone());
    let place = match (frame.is_native(), source, frame.line_number()) {
        (true, _, _) => "Native Method".to_string(),
        (false, None, _) => "Unknown Source".to_string(),
        (false, Some(source), 0) => source,
        (false, Some(source), line) => format!("{source}:{line}"),
    };
    format!(
        "{}.{}({module}{place})",
        match &class {
            Some(class) => class.external_name(),
            None => class_name,
        },
        name_of(frame.method().method_name())
    )
}

/// Writes the threads that wait for one another in a circle, and how many circles there are.
fn write_deadlocks(dump: &mut String, seen: &[Seen]) {
    let by_ref: HashMap<i32, &Seen> = seen.iter().map(|one| (one.thread_ref, one)).collect();
    let owned = seen.iter().filter(|thread| thread.owner_ref != 0);
    let waits_for: HashMap<i32, i32> = owned
        .map(|thread| (thread.thread_ref, thread.owner_ref))
        .collect();
    let all: Vec<i32> = seen.iter().map(|thread| thread.thread_ref).collect();
    let circles = circles(&in_circles(&all, &waits_for), &waits_for);
    for circle in &circles {
        dump.push_str("Found one Java-level deadlock:\n=============================\n");
        let threads = || circle.iter().filter_map(|reference| by_ref.get(reference));
        for thread in threads() {
            let Some((object, awaits)) = &thread.awaited else {
                continue;
            };
            let owner = by_ref
                .get(&thread.owner_ref)
                .map_or("", |owner| &owner.name);
            let (what, held) = match awaits {
                Awaits::AnUnpark => ("waiting for ownable synchronizer", "which is held by"),
                _ => ("waiting to lock monitor", "which is held by"),
            };
            let _ = writeln!(
                dump,
                "\"{}\":\n  {what} {object},\n  {held} \"{owner}\"\n",
                thread.name
            );
        }
        dump.push_str("Java stack information for the threads listed above:\n");
        dump.push_str("===================================================\n");
        for thread in threads() {
            let _ = writeln!(dump, "\"{}\":", thread.name);
            write_stack(dump, thread);
        }
        dump.push('\n');
    }
    match circles.len() {
        0 => {}
        1 => dump.push_str("Found 1 deadlock.\n\n"),
        count => {
            let _ = writeln!(dump, "Found {count} deadlocks.\n");
        }
    }
}

/// The circles that the threads `in_one` are in, each of which is in one: each from its first thread
/// on, in the order in which one waits for the next.
fn circles(in_one: &[i32], waits_for: &HashMap<i32, i32>) -> Vec<Vec<i32>> {
    let mut circles: Vec<Vec<i32>> = Vec::new();
    for &start in in_one {
        if circles.iter().any(|circle| circle.contains(&start)) {
            continue;
        }
        let mut circle = vec![start];
        let mut thread = waits_for.get(&start);
        while let Some(&next) = thread.filter(|next| **next != start) {
            circle.push(next);
            thread = waits_for.get(&next);
        }
        circles.push(circle);
    }
    circles
}

/// The time by the clock on the wall: `2027-01-02 01:57:17`.
#[cfg(unix)]
fn local_time() -> Option<String> {
    use nix::libc;
    // SAFETY: both calls take what they write to, and zeros are a value of the structure.
    let time = unsafe {
        let now = libc::time(std::ptr::null_mut());
        let mut time: libc::tm = std::mem::zeroed();
        if libc::localtime_r(&now, &mut time).is_null() {
            return None;
        }
        time
    };
    Some(format!(
        "{:04}-{:02}-{:02} {:02}:{:02}:{:02}",
        time.tm_year + 1900,
        time.tm_mon + 1,
        time.tm_mday,
        time.tm_hour,
        time.tm_min,
        time.tm_sec
    ))
}

#[cfg(windows)]
fn local_time() -> Option<String> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn should_name_an_object_by_its_reference_and_its_class() {
        let object = Object {
            reference: 42,
            class: "java.lang.Object".to_string(),
        };
        let expected = "<0x000000000000002a> (a java.lang.Object)";
        assert_eq!(object.to_string(), expected);
    }

    #[test]
    fn should_tell_how_a_thread_waits() {
        let object = || Object {
            reference: 1,
            class: String::new(),
        };
        let on = |awaits| Some((object(), awaits));
        let words = |state, awaited, method| {
            let (state, how, _) = state_of(state, &awaited, method);
            format!("{state}{how}")
        };
        use thread_status::{BLOCKED, RUNNABLE, TIMED_WAITING, WAITING};
        assert_eq!(words(RUNNABLE, None, "sleepy"), "RUNNABLE");
        assert_eq!(
            words(BLOCKED, on(Awaits::ToEnter), "run"),
            "BLOCKED (on object monitor)"
        );
        assert_eq!(
            words(WAITING, on(Awaits::ANotification), "wait0"),
            "WAITING (on object monitor)"
        );
        assert_eq!(
            words(WAITING, on(Awaits::AnUnpark), "park"),
            "WAITING (parking)"
        );
        assert_eq!(words(WAITING, None, "park"), "WAITING (parking)");
        assert_eq!(
            words(TIMED_WAITING, None, "sleepNanos0"),
            "TIMED_WAITING (sleeping)"
        );
    }

    #[test]
    fn should_find_each_circle_once() {
        // 1 → 2 → 1, 3 → 4 → 5 → 3, and 6 waits for one of them
        let waits_for = HashMap::from([(1, 2), (2, 1), (3, 4), (4, 5), (5, 3), (6, 1)]);
        let in_one = in_circles(&[1, 2, 3, 4, 5, 6], &waits_for);
        assert_eq!(circles(&in_one, &waits_for), [vec![1, 2], vec![3, 4, 5]]);
    }
}
