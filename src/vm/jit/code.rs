//! The code generator and the memory of the code it makes: with `translate/` the one place
//! that names Cranelift (`docs/jit.md` §5, §6).
//!
//! What is here is what the translation of a method stands on: the generator for the machine
//! the VM runs on, memory that machine code can be written to and run from, and the proof
//! that the two work, which the VM takes when the compiler is turned on
//! ([`Generator::tries_itself`]).

use super::memory::{CodeMemory, Writing};
use super::runtime::Entry;
use cranelift_codegen::ir::{types, AbiParam, InstBuilder, Value};
use cranelift_codegen::isa::CallConv;
use cranelift_codegen::settings::{self, Configurable};
use cranelift_frontend::{FunctionBuilder, FunctionBuilderContext};
use cranelift_jit::{JITBuilder, JITModule};
use cranelift_module::{default_libcall_names, Linkage, Module};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Mutex;

/// What keeps the crates of the code generator to their warnings in the log of the VM, as
/// `tracing` takes it. At the level `info`, which the log has without `RUST_LOG`, they write
/// out every function they generate.
pub(super) const QUIET_IN_THE_LOG: &str = "cranelift_jit=warn,cranelift_codegen=warn,\
     cranelift_frontend=warn,cranelift_module=warn,cranelift_native=warn,regalloc2=warn";

/// Whether Cranelift verifies a function before it makes machine code of it: it looks whether
/// the instructions that `translate` wrote are well formed, at several places of a compile.
///
/// What the verifier finds is a fault of the compiler of the VM, not of a program, and it
/// takes a third of the time of a compile. So it is on in a build with debug assertions,
/// which is every build that CI tests and a debug build of a developer, and off in a plain
/// release build.
const VERIFIES: bool = cfg!(debug_assertions);

/// A function of machine code that adds two numbers: what the generator makes to try itself.
pub(super) type Sum = extern "C" fn(i64, i64) -> i64;

/// The code generator of this run of the VM, for the machine it runs on.
///
/// One thread at a time generates code. What was generated before is not touched by that: a
/// thread runs it while another generates more. Code is never freed, as no class is ever
/// unloaded, so the memory of the code is there for as long as the VM runs.
pub(super) struct Generator {
    module: Mutex<Backend>,
    /// The machine the code is for, as Cranelift names it: `aarch64-apple-darwin`.
    machine: String,
    /// How many functions were made, for the name of the next.
    made: AtomicU32,
}

/// A function that was generated.
pub(super) struct Generated {
    /// Where its machine code begins. The memory of the code can be run, and is never freed.
    pub(super) code: *const u8,
    /// How many bytes of machine code it is.
    pub(super) bytes: usize,
}

/// The Cranelift module, which a thread has only behind the lock of its [`Generator`].
struct Backend(JITModule);

// SAFETY: a `JITModule` has pointers to the memory of the code it made, which is why it is no
// `Send` by itself. That memory is the module's own, and nothing of the module is of one
// thread: whichever thread holds the lock of the generator has all of it.
unsafe impl Send for Backend {}

impl Generator {
    /// The generator for the machine the VM runs on. Fails with the words of Cranelift if it
    /// has no generator for that machine.
    pub(super) fn for_this_machine() -> Result<Self, String> {
        let mut flags = settings::builder();
        // the code is called by its address, and calls the VM by addresses: nothing is linked
        flags
            .set("use_colocated_libcalls", "false")
            .map_err(|error| error.to_string())?;
        flags
            .set("is_pic", "false")
            .map_err(|error| error.to_string())?;
        flags
            .set("enable_verifier", if VERIFIES { "true" } else { "false" })
            .map_err(|error| error.to_string())?;
        let isa = cranelift_native::builder()
            .map_err(|message| message.to_string())?
            .finish(settings::Flags::new(flags))
            .map_err(|error| error.to_string())?;
        let machine = isa.triple().to_string();
        let mut builder = JITBuilder::with_isa(isa, default_libcall_names());
        builder.memory_provider(Box::new(CodeMemory::new()));
        let module = JITModule::new(builder);
        Ok(Self {
            module: Mutex::new(Backend(module)),
            machine,
            made: AtomicU32::new(0),
        })
    }

    /// The machine the code is for.
    pub(super) fn machine(&self) -> &str {
        &self.machine
    }

    /// Generates a function that takes `parameters` values of 64 bits and returns `results` of
    /// them, in the calling convention of C on this machine. `body` writes its instructions:
    /// it gets the builder at the first block of the function, the parameters of the function,
    /// and the calling convention, for the functions of the VM that the code calls.
    ///
    /// Every value that goes in or out of generated code is of 64 bits. A machine has rules of
    /// its own for who widens a narrower one, the caller or the function that is called, and
    /// with 64 bits there is nothing to widen.
    ///
    /// Fails with the words of `body`, or with those of Cranelift if the code could not be
    /// generated, or the memory for it could not be had or made to run.
    pub(super) fn generate(
        &self,
        parameters: usize,
        results: usize,
        body: impl FnOnce(&mut FunctionBuilder<'_>, &[Value], CallConv) -> Result<(), String>,
    ) -> Result<Generated, String> {
        let mut module = self
            .module
            .lock()
            .map_err(|_| "a thread failed while it generated code".to_string())?;
        let module = &mut module.0;

        let mut context = module.make_context();
        let target = module.target_config();
        let signature = &mut context.func.signature;
        signature
            .params
            .extend(std::iter::repeat_n(AbiParam::new(types::I64), parameters));
        signature
            .returns
            .extend(std::iter::repeat_n(AbiParam::new(types::I64), results));

        let mut builder_context = FunctionBuilderContext::new();
        let mut builder = FunctionBuilder::new(&mut context.func, &mut builder_context);
        let first = builder.create_block();
        builder.append_block_params_for_function_params(first);
        builder.switch_to_block(first);
        let given = builder.block_params(first).to_vec();
        body(&mut builder, &given, target.default_call_conv)?;
        builder.seal_all_blocks();
        builder.finalize(target);

        let name = format!("generated{}", self.made.fetch_add(1, Ordering::Relaxed));
        let id = module
            .declare_function(&name, Linkage::Local, &context.func.signature)
            .map_err(|error| error.to_string())?;
        let writing = Writing::start();
        module
            .define_function(id, &mut context)
            .map_err(|error| format!("{error:?}"))?;
        let bytes = context
            .compiled_code()
            .map_or(0, |code| code.code_info().total_size as usize);
        module.clear_context(&mut context);
        module
            .finalize_definitions()
            .map_err(|error| error.to_string())?;
        drop(writing);
        Ok(Generated {
            code: module.get_finalized_function(id),
            bytes,
        })
    }

    /// Generates a function that adds two numbers, and returns it as machine code that can be
    /// called.
    pub(super) fn sum(&self) -> Result<Sum, String> {
        let generated = self.generate(2, 1, |builder, given, _| {
            let sum = builder.ins().iadd(given[0], given[1]);
            builder.ins().return_(&[sum]);
            Ok(())
        })?;
        // SAFETY: `generated.code` is where the machine code of a function begins that was
        // generated with two parameters of 64 bits and a result of 64 bits, in the calling
        // convention of C on this machine. Its memory was made to run, and is never freed.
        Ok(unsafe { std::mem::transmute::<*const u8, Sum>(generated.code) })
    }

    /// Generates the code of a method: a function of what the VM hands to the calls of the
    /// code, of where the slots of the frame are, of where the flag is that asks the thread
    /// to stop, and of the number of the block to start at, which returns how it left. `body` writes its
    /// instructions, as for [`Self::generate`].
    /// Returns the code as a function that can be called, and how many bytes of machine code
    /// it is.
    pub(super) fn method(
        &self,
        body: impl FnOnce(&mut FunctionBuilder<'_>, &[Value], CallConv) -> Result<(), String>,
    ) -> Result<(Entry, usize), String> {
        let generated = self.generate(4, 1, body)?;
        // SAFETY: `generated.code` is where the machine code of a function begins that was
        // generated with four parameters of 64 bits and a result of 64 bits, in the calling convention
        // of C on this machine: a pointer is 64 bits on every machine the generator has. Its
        // memory was made to run, and is never freed.
        let entry = unsafe { std::mem::transmute::<*const u8, Entry>(generated.code) };
        Ok((entry, generated.bytes))
    }

    /// Makes sure that this machine runs what the generator makes: generates a function, runs
    /// it, and looks at what it returns. Fails with the reason if it does not.
    pub(super) fn tries_itself(&self) -> Result<(), String> {
        let sum = self.sum()?;
        match sum(40, 2) {
            42 => Ok(()),
            other => Err(format!(
                "generated code gave {other} for the sum of 40 and 2"
            )),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicBool;
    use std::sync::Barrier;

    #[test]
    fn should_generate_a_function_that_runs_and_is_right() {
        let generator = Generator::for_this_machine().unwrap();
        let sum = generator.sum().unwrap();
        assert_eq!(sum(40, 2), 42);
        assert_eq!(sum(-7, 7), 0);
        assert_eq!(sum(i64::MAX, 1), i64::MIN);
        assert_eq!(sum(i64::MIN, -1), i64::MAX);
        assert_eq!(sum(1 << 40, 1 << 40), 1 << 41);
    }

    #[test]
    fn should_try_itself() {
        let generator = Generator::for_this_machine().unwrap();
        generator.tries_itself().unwrap();
        generator.tries_itself().unwrap();
    }

    #[test]
    fn should_verify_a_function_in_a_build_with_debug_assertions_only() {
        let generator = Generator::for_this_machine().unwrap();
        let module = generator.module.lock().unwrap();
        let verifies = module.0.isa().flags().enable_verifier();
        assert_eq!(verifies, cfg!(debug_assertions));
    }

    #[test]
    #[cfg(debug_assertions)]
    fn should_refuse_a_function_that_the_verifier_finds_a_fault_in() {
        let generator = Generator::for_this_machine().unwrap();
        // a function that is to return a value, and returns none
        let refused = generator.generate(0, 1, |builder, _, _| {
            builder.ins().return_(&[]);
            Ok(())
        });
        let Err(reason) = refused else {
            panic!("a function with a fault was generated");
        };
        assert!(reason.contains("Verifier"), "{reason}");
        // the generator goes on after it
        let sum = generator.sum().unwrap();
        assert_eq!(sum(40, 2), 42);
    }

    #[test]
    fn should_name_the_machine_it_generates_code_for() {
        let generator = Generator::for_this_machine().unwrap();
        let machine = generator.machine();
        assert!(
            machine.starts_with(std::env::consts::ARCH),
            "{machine} on {}",
            std::env::consts::ARCH
        );
    }

    #[test]
    fn should_keep_each_function_it_generated() {
        let generator = Generator::for_this_machine().unwrap();
        let functions: Vec<Sum> = (0..200).map(|_| generator.sum().unwrap()).collect();
        // each has code of its own, and all of them still run
        let mut places: Vec<usize> = functions.iter().map(|sum| *sum as usize).collect();
        places.sort_unstable();
        places.dedup();
        assert_eq!(places.len(), functions.len());
        for (number, sum) in functions.iter().enumerate() {
            assert_eq!(sum(number as i64, 1), number as i64 + 1);
        }
    }

    #[test]
    fn should_generate_code_on_one_thread_while_others_run_code() {
        let generator = Generator::for_this_machine().unwrap();
        let first = generator.sum().unwrap();
        let done = AtomicBool::new(false);
        // of the three threads that run code and the two that generate it
        let running = Barrier::new(5);

        std::thread::scope(|scope| {
            // three threads run what was generated before, for as long as two generate more
            let runners: Vec<_> = (0..3)
                .map(|_| {
                    scope.spawn(|| {
                        running.wait();
                        let mut calls = 0;
                        while !done.load(Ordering::Relaxed) {
                            assert_eq!(first(calls, 5), calls + 5);
                            calls += 1;
                        }
                    })
                })
                .collect();
            let generators: Vec<_> = (0..2)
                .map(|_| {
                    scope.spawn(|| {
                        running.wait();
                        for round in 0..100 {
                            let sum = generator.sum().unwrap();
                            assert_eq!(sum(round, round), 2 * round);
                        }
                    })
                })
                .collect();
            for thread in generators {
                thread.join().unwrap();
            }
            done.store(true, Ordering::Relaxed);
            for thread in runners {
                thread.join().unwrap();
            }
        });
        // what was generated first runs after all of that
        assert_eq!(first(1, 1), 2);
    }
}
