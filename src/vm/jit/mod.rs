//! The just-in-time compiler, and the door to it: the functions here are the only ones of this
//! folder that the rest of the VM calls. `docs/jit.md` tells the design and the plan.
//!
//! Unless `-Xint` says otherwise, the VM makes its code generator ready and has it try itself, and then counts
//! the calls and the loop rounds of each method. A method whose count gets to the threshold is
//! hot: it is compiled, `-Xlog:jit` tells what became of it, and the interpreter loop enters
//! its code from then on, where a frame of the method is at a way in.
//!
//! The compiler is a feature of the crate, `jit`, which is on by default. This is the one file
//! that asks whether it is on. A build without it has the same door, and behind it neither
//! the code generator nor the translation: its compiler is never on, and no method has code.

// A build without the feature has nothing that makes code, so nothing there asks for the depth
// of the operand stack at an instruction.
#[cfg_attr(not(feature = "jit"), allow(dead_code))]
mod blocks;
#[cfg(all(test, feature = "jit"))]
mod both_ways;
#[cfg(feature = "jit")]
mod code;
// A build without the feature has nothing that makes code, so nothing there asks where a slot
// of a frame is.
#[cfg_attr(not(feature = "jit"), allow(dead_code))]
mod frame;
mod log;
#[cfg(feature = "jit")]
mod memory;
mod policy;
// A build without the feature has nothing that makes code, so nothing there calls what keeps
// the code of a method and what the code calls.
#[cfg_attr(not(feature = "jit"), allow(dead_code))]
mod runtime;
mod totals;
#[cfg(feature = "jit")]
mod translate;

#[cfg(test)]
pub(crate) use policy::turn_on_for_this_test;
pub(crate) use policy::OfMethod;
pub(crate) use totals::{code_memory, compile_time};

use crate::vm::error::Result;
use crate::vm::method_area::java_class::Refs;
use crate::vm::method_area::loaded_classes::CLASSES;
use crate::vm::stack::stack_frame::FrameMethod;
use blocks::{Blocks, Constants};
use jclassmodel::constant_pool::{ConstantPool, ConstantPoolLookup};
use jdescriptor::{MethodDescriptor, TypeDescriptor};

/// Reads the options of the compiler as the VM starts: `-Xjit`, `-Xint`, `-Xcomp` and
/// `-Xlog:jit` among `jvm_options`, those after `-X`, and `-XX:CompileThreshold` among
/// `advanced_jvm_options`, those after `-XX:`. Fails for a threshold that is no number, or
/// one that is out of range.
///
/// If the compiler is on, its code generator is made ready and tries itself. A VM that has no
/// generator, or a machine that does not run what it generates, is no reason not to run the
/// program: the VM interprets, and tells so on the standard error if it was asked for the compiler.
pub(crate) fn init(jvm_options: &[String], advanced_jvm_options: &[String]) -> Result<()> {
    policy::init(jvm_options, advanced_jvm_options)?;
    log::init(jvm_options);
    if policy::on() {
        match start() {
            Ok(machine) => log::machine(machine),
            Err(reason) => {
                policy::turn_off();
                if policy::was_asked_for() {
                    eprintln!("rusty-jvm warning: -Xjit: {reason}. The program is interpreted.");
                }
            }
        }
    }
    Ok(())
}

/// Makes the code generator of this run of the VM ready, and has it try itself: it generates
/// a small function and runs it. Returns the machine that it generates code for, or the reason
/// that the VM has no compiler to turn on.
#[cfg(feature = "jit")]
fn start() -> std::result::Result<&'static str, String> {
    generator().map(code::Generator::machine)
}

/// The code generator of this run of the VM, which tried itself when it was made: for as long
/// as the VM runs, as the code it makes is never freed.
#[cfg(feature = "jit")]
fn generator() -> std::result::Result<&'static code::Generator, String> {
    use code::Generator;
    use std::sync::OnceLock;

    static GENERATOR: OnceLock<Generator> = OnceLock::new();

    if let Some(generator) = GENERATOR.get() {
        return Ok(generator);
    }
    let generator = Generator::for_this_machine()
        .map_err(|reason| format!("there is no code generator for this machine ({reason})"))?;
    generator
        .tries_itself()
        .map_err(|reason| format!("this machine does not run generated code ({reason})"))?;
    Ok(GENERATOR.get_or_init(|| generator))
}

/// A build without the feature `jit` has no compiler to turn on.
#[cfg(not(feature = "jit"))]
fn start() -> std::result::Result<&'static str, String> {
    Err("this build has no just-in-time compiler".to_string())
}

/// What the log of the VM is told so that the code generator stays quiet in it, in the words
/// of `RUST_LOG`: `None` in a build that has no code generator.
pub(crate) fn quiet_in_the_log() -> Option<&'static str> {
    #[cfg(feature = "jit")]
    return Some(code::QUIET_IN_THE_LOG);
    #[cfg(not(feature = "jit"))]
    None
}

/// Whether the compiler is on: the options turned it on, and the VM has one that works. It is
/// the test of one flag, and a branch backward asks it.
#[cfg_attr(optimized, inline(always))]
pub(crate) fn on() -> bool {
    policy::on()
}

/// The loop of a run with the compiler on: it enters the code of a method where a frame is at
/// a way in and its method has code, and interprets otherwise.
pub(crate) use runtime::run;

/// Compiles `method`, which got hot, and keeps the code with the method: the loop enters it
/// the next time a frame of the method is at a way in. `-Xlog:jit` tells what became of the
/// method, or why it is not compiled.
fn compile(method: &FrameMethod) {
    compile_now(method, false);
}

/// Looks again at `method`, whose code has waited long for what the interpreter had not
/// found when the code was made, and compiles it again if the interpreter has found any of
/// it since: code that is made now has fewer instructions that wait, or has methods
/// inside, or calls methods by itself, whose classes had not been met. The new code is the
/// code of the method from here on, and `-Xlog:jit` tells what became of the method in a line
/// that starts with `again`.
///
/// A method whose code is as good as code can be now is left as it is, and its waits are
/// counted anew. One that was compiled again as often as a method is has its waits counted
/// no more.
fn compile_again(method: &FrameMethod) {
    let of_method = method.jit();
    let Some(has) = of_method.compiled() else {
        return;
    };
    if !of_method.can_be_compiled_again() {
        return;
    }
    if has_more_now(method, has) {
        compile_now(method, true);
    } else {
        of_method.count_the_waits_anew();
    }
}

/// Whether code of `method` that is made now does more by itself than `has`, the code that the
/// method has: fewer of its instructions wait for what the interpreter has not found, or it has
/// other methods inside, or calls others on objects.
#[cfg(feature = "jit")]
fn has_more_now(method: &FrameMethod, has: &runtime::Compiled) -> bool {
    let (code, blocks, refs) = (method.code(), has.blocks(), method.refs());
    translate::waiting_in(code, blocks, refs) < has.waiting()
        || translate::called_in(code, blocks, refs) != has.called()
}

/// A build without the feature `jit` makes no code, and none again.
#[cfg(not(feature = "jit"))]
fn has_more_now(_: &FrameMethod, _: &runtime::Compiled) -> bool {
    false
}

/// [`compile`], for the first code of a method or, if `again` is set, for code that takes
/// the place of what the method has.
fn compile_now(method: &FrameMethod, again: bool) {
    let started = std::time::Instant::now();
    let compiled = blocks_of(method).and_then(|blocks| {
        let found = (blocks.blocks().len(), blocks.ways_in().len());
        let slots = frame::Slots::new(method.locals());
        // what the interpreter has found of the class by now: the code is made by it
        let refs = method.refs();
        translated(method, blocks, slots, refs).map(|translated| (found, translated))
    });
    let took = started.elapsed();
    match compiled {
        Ok(((blocks, ways_in), (compiled, made))) => {
            method.jit().keep(compiled);
            totals::count(took, made.bytes);
            log::compiled(method, again, (blocks, ways_in), made, took);
        }
        Err(reason) => {
            totals::count(took, 0);
            log::not_compiled(method, &reason);
        }
    }
}

/// The machine code of `method`, whose code is cut into `blocks` and whose frames have the
/// slots `slots`, and what the compiler made of the method. `refs` is what the interpreter
/// has found of the constants of the method's class.
#[cfg(feature = "jit")]
fn translated(
    method: &FrameMethod,
    blocks: Blocks,
    slots: frame::Slots,
    refs: Option<&'static Refs>,
) -> std::result::Result<(runtime::Compiled, log::Made), String> {
    let of_the_method = translate::frames::OfTheMethod::of(method);
    // read before the code is made: a class that is met meanwhile is one that the code lacks
    let called = translate::called_in(method.code(), &blocks, refs);
    let translated = translate::translate(
        generator()?,
        method.code(),
        &blocks,
        slots,
        refs,
        of_the_method,
    )?;

    let compiled = runtime::Compiled::new(translated.entry, blocks, translated.waiting, called);
    Ok((compiled, translated.made))
}

/// A build without the feature `jit` compiles nothing. It never gets here: its compiler is
/// never on.
#[cfg(not(feature = "jit"))]
fn translated(
    _method: &FrameMethod,
    _blocks: Blocks,
    _slots: frame::Slots,
    _refs: Option<&'static Refs>,
) -> std::result::Result<(runtime::Compiled, log::Made), String> {
    Err("this build has no just-in-time compiler".to_string())
}

/// The blocks of `method`, or the reason that it is not compiled.
fn blocks_of(method: &FrameMethod) -> std::result::Result<Blocks, String> {
    let class = CLASSES
        .get(method.class_name())
        .map_err(|error| error.to_string())?;
    let handlers: Vec<usize> = method
        .exception_table()
        .records()
        .iter()
        .map(|record| record.handler_pc() as usize)
        .collect();
    Blocks::of(
        method.code(),
        &handlers,
        method.operand_stack_slots(),
        &ConstantsOf(class.constant_pool()),
    )
    .map_err(|refused| refused.to_string())
}

/// What the blocks need of the constants of a class, read off its constant pool.
struct ConstantsOf<'a>(&'a ConstantPool);

impl ConstantsOf<'_> {
    /// How many slots the arguments of a method of the descriptor `descriptor` take, and how
    /// many its result.
    fn slots_of_a_call(descriptor: &str) -> Option<(usize, usize)> {
        let descriptor: MethodDescriptor = descriptor.parse().ok()?;
        let arguments = descriptor
            .parameter_types()
            .iter()
            .map(slots_of)
            .sum::<Option<usize>>()?;
        let result = match descriptor.return_type() {
            TypeDescriptor::Void => 0,
            returned => slots_of(returned)?,
        };
        Some((arguments, result))
    }
}

impl Constants for ConstantsOf<'_> {
    fn field_slots(&self, index: u16) -> Option<usize> {
        let (_, _, descriptor) = self.0.get_full_field_info(index)?;
        slots_of(&descriptor.parse().ok()?)
    }

    fn call_slots(&self, index: u16) -> Option<(usize, usize)> {
        let (_, _, descriptor) = self
            .0
            .get_full_method_info(index)
            .or_else(|| self.0.get_full_interfacemethodref_info(index))?;
        Self::slots_of_a_call(&descriptor)
    }

    fn dynamic_call_slots(&self, index: u16) -> Option<(usize, usize)> {
        let (_, _, descriptor) = self.0.get_invoke_dynamic(index)?;
        Self::slots_of_a_call(&descriptor)
    }
}

/// How many slots a value of the type `of` takes: two for a `long` and a `double`, one for
/// any other, and `None` for `void`, which no value is of.
fn slots_of(of: &TypeDescriptor) -> Option<usize> {
    match of {
        TypeDescriptor::Void => None,
        TypeDescriptor::Long | TypeDescriptor::Double => Some(2),
        _ => Some(1),
    }
}

/// Counts a call of `method`: a frame of it starts. With `-Xint` it counts nothing, and
/// costs the test of one flag.
#[cfg_attr(optimized, inline(always))]
pub(crate) fn count_call(method: &FrameMethod) {
    if policy::on() {
        policy::count(method);
    }
}

/// Counts a round of a loop of `method`, with the compiler on: a branch of it went backward.
/// Whoever calls it asked [`on`] first, and left its note on the frame: with `-Xint` a
/// branch backward costs the test of that one flag.
#[cfg_attr(optimized, inline(always))]
pub(crate) fn count_loop_round(method: &FrameMethod) {
    policy::count(method);
}

#[cfg(test)]
mod tests {
    use crate::vm::stack::stack_frame::{ExceptionTable, FrameMethod, StackFrame, StackFrames};
    use std::collections::BTreeMap;
    use std::sync::Arc;

    fn method() -> &'static FrameMethod {
        FrameMethod::new(
            Arc::new("sum:(I)J".to_string()),
            Arc::new("samples/jit/Sum".to_string()),
            1,
            1,
            // `goto` back to itself by three bytes, after three bytes of nothing
            Arc::new(vec![0, 0, 0, 167, 0xff, 0xfd]),
            Arc::new(BTreeMap::new()),
            Arc::new(ExceptionTable::new(Vec::new())),
        )
        .kept()
    }

    #[test]
    #[cfg(feature = "jit")]
    fn should_have_a_code_generator_that_tried_itself_for_this_machine() {
        let machine = super::start().unwrap();
        assert!(
            machine.starts_with(std::env::consts::ARCH),
            "{machine} on {}",
            std::env::consts::ARCH
        );
        // and the same one the next time it is asked for
        assert_eq!(super::start().unwrap(), machine);
    }

    #[test]
    #[cfg(not(feature = "jit"))]
    fn should_have_no_compiler_to_turn_on_in_a_build_without_the_feature() {
        assert_eq!(
            super::start().unwrap_err(),
            "this build has no just-in-time compiler"
        );
    }

    #[test]
    fn should_count_nothing_while_the_compiler_is_off() {
        // The compiler is off in the VM of the unit tests: a
        // call and a loop round get to the door, and the door counts neither.
        let method = method();
        let mut stack_frames = StackFrames::new(Vec::new());
        for _ in 0..3 {
            stack_frames.new_frame(StackFrame::new(method)).unwrap();
        }
        let frame = stack_frames.last_mut().unwrap();
        frame.advance_pc(3);
        for _ in 0..5 {
            frame.advance_pc(-3);
            frame.advance_pc_wide(3);
            frame.advance_pc_wide(-3);
            frame.advance_pc(3);
        }

        assert_eq!(method.jit().counted(), 0);
    }
}
