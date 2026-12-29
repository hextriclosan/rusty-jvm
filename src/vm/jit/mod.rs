//! The just-in-time compiler, and the door to it: the functions here are the only ones of this
//! folder that the rest of the VM calls. `docs/jit.md` tells the design and the plan.
//!
//! Nothing of a program is compiled yet. With `-Xjit` the VM makes its code generator ready
//! and has it try itself, and then counts the calls and the loop rounds of each method: a
//! method whose count gets to the threshold is hot, and `-Xlog:jit` names it.
//!
//! The compiler is a feature of the crate, `jit`, which is on by default. This is the one file
//! that asks whether it is on: a build without it has the same door, and nothing behind it.

mod blocks;
#[cfg(feature = "jit")]
mod code;
mod log;
mod policy;

pub(crate) use policy::OfMethod;

use crate::vm::error::Result;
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
/// If the options turn the compiler on, its code generator is made ready and tries itself.
/// A VM that has no generator, or a machine that does not run what it generates, is no reason
/// not to run the program: the VM tells so on the standard error, and interprets.
pub(crate) fn init(jvm_options: &[String], advanced_jvm_options: &[String]) -> Result<()> {
    policy::init(jvm_options, advanced_jvm_options)?;
    log::init(jvm_options);
    if policy::on() {
        match start() {
            Ok(machine) => log::machine(machine),
            Err(reason) => {
                policy::turn_off();
                eprintln!("rusty-jvm warning: -Xjit: {reason}. The program is interpreted.");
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
    use code::Generator;
    use std::sync::OnceLock;

    /// The code generator, for as long as the VM runs: the code it makes is never freed.
    static GENERATOR: OnceLock<Generator> = OnceLock::new();

    if let Some(generator) = GENERATOR.get() {
        return Ok(generator.machine());
    }
    let generator = Generator::for_this_machine()
        .map_err(|reason| format!("there is no code generator for this machine ({reason})"))?;
    generator
        .tries_itself()
        .map_err(|reason| format!("this machine does not run generated code ({reason})"))?;
    Ok(GENERATOR.get_or_init(|| generator).machine())
}

/// A build without the feature `jit` has no compiler to turn on.
#[cfg(not(feature = "jit"))]
fn start() -> std::result::Result<&'static str, String> {
    Err("this build has no just-in-time compiler".to_string())
}

/// Compiles `method`, which got hot. For now that is the first step alone: its code is cut
/// into blocks, with the ways in and the depth of the operand stack at every instruction, and
/// `-Xlog:jit` tells what was found. A method that cannot be followed is told with the reason.
fn compile(method: &FrameMethod) {
    match blocks_of(method) {
        Ok(blocks) => log::blocks(method, &blocks),
        Err(reason) => log::not_compiled(method, &reason),
    }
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

/// Counts a call of `method`: a frame of it starts. Without `-Xjit` it counts nothing, and
/// costs the test of one flag.
#[cfg_attr(optimized, inline(always))]
pub(crate) fn count_call(method: &FrameMethod) {
    if policy::on() {
        policy::count(method);
    }
}

/// Counts a round of a loop of `method`: a branch of it went backward. Without `-Xjit` it
/// counts nothing, and costs the test of one flag.
#[cfg_attr(optimized, inline(always))]
pub(crate) fn count_loop_round(method: &FrameMethod) {
    if policy::on() {
        policy::count(method);
    }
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
    fn should_count_nothing_without_the_option_that_turns_the_compiler_on() {
        // The unit tests run a VM that was started with no option, so the compiler is off: a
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
