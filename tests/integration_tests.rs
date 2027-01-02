mod utils;

use std::collections::HashMap;
use std::env;
use std::fs::File;
use std::io::Write;
use std::path::Path;
use std::process::Stdio;
use utils::assert_success;

#[ctor::ctor(unsafe)]
fn before_tests() {
    utils::ensure_jni_test_lib_is_built();
}

#[test]
fn should_deal_with_abstract_class_without_interface_implementation() {
    assert_success(
        "samples.inheritance.abstractclasswithoutimpl.AbstractClassWithoutInterfaceImplementation",
        "2\n",
    );
}

#[test]
fn should_create_array_class_type() {
    assert_success(
        "samples.reflection.trivial.ArrayClass",
        r#"Analyzing class: [[[I
----------------------------------------
Class: class [[[I
  isPrimitive: false
  isArray: true
Class: class [[I
  isPrimitive: false
  isArray: true
Class: class [I
  isPrimitive: false
  isArray: true
Class: int
  isPrimitive: true
  isArray: false
End of analysis.
========================================

Analyzing class: [[Ljava.lang.String;
----------------------------------------
Class: class [[Ljava.lang.String;
  isPrimitive: false
  isArray: true
Class: class [Ljava.lang.String;
  isPrimitive: false
  isArray: true
Class: class java.lang.String
  isPrimitive: false
  isArray: false
End of analysis.
========================================

Analyzing class: [[Ljava.lang.Runnable;
----------------------------------------
Class: class [[Ljava.lang.Runnable;
  isPrimitive: false
  isArray: true
Class: class [Ljava.lang.Runnable;
  isPrimitive: false
  isArray: true
Class: interface java.lang.Runnable
  isPrimitive: false
  isArray: false
End of analysis.
========================================

"#,
    );
}

#[test]
fn empty_string_in_cpool() {
    assert_success(
        "samples.javacore.strings.trivial.EmptyStringInCPool",
        "Empty string has length 0\n",
    );
}

#[test]
fn should_calculate_hashcodes() {
    assert_success(
        "samples.javacore.hashcodes.trivial.HashCodeExample",
        r#"customHashCode1: 310
customHashCode2: 620
customHashCode1 != identityHashCode1: true
customHashCode2 != identityHashCode2: true
objectHashCode1 != objectHashCode2: true
objectHashCode1 == objectIdentityHashCode1: true
objectHashCode2 == objectIdentityHashCode2: true
hashCodeOfNull: 0
"#,
    );
}

#[test]
fn should_call_interface_default_method() {
    assert_success(
        "samples.inheritance.interfacedefaultmethoddirectcall.InterfaceDefaultMethodDirectCall",
        "31\n",
    );
}

#[test]
fn should_not_resolve_instance_call_to_static_interface_method() {
    assert_success(
        "samples.inheritance.staticanddefaultmethodsamesignature.StaticAndDefaultMethodSameSignature",
        r#"default WithDefault.describe
default WithDefault.describe
default WithDefault.describe
static WithStatic.describe
static Impl.describeStatically
"#,
    );
}

#[test]
fn should_call_object_methods() {
    assert_success("samples.javacore.object.trivial.ObjectMethods", "1\n");
}

#[test]
fn should_check_if_class_is_interface() {
    assert_success(
        "samples.reflection.trivial.classisinterface.ClassIsInterfaceExample",
        "1\n",
    );
}

#[test]
fn should_report_sealed_classes_and_their_permitted_subclasses() {
    const ENTRY: &str = "samples.reflection.sealed.SealedClassesExample";
    const EXPECTED: &str = r#"Shape: sealed true, permits [Shape$Circle, Square, Polygon]
Shape$Circle: sealed false, permits null
Square: sealed false, permits null
Polygon: sealed false, permits null
Hexagon: sealed false, permits null
Vehicle: sealed true, permits [Car, Truck]
Car: sealed false, permits null
Direction: sealed true, permits [Direction$1]
Planet: sealed false, permits null
SealedClassesExample: sealed false, permits null
[LShape;: sealed false, permits null
int: sealed false, permits null
annotation: labelled method
"#;
    assert_eq!(
        utils::run_reference_jvm(&[], ENTRY).stdout,
        EXPECTED,
        "the reference JVM disagrees with the expectation"
    );
    assert_success(ENTRY, EXPECTED);
}

#[test]
fn should_clone_cloneables() {
    assert_success(
        "samples.javacore.cloneable.trivial.CloneExample",
        r#"cloneable and anotherCloneable have different references but the same content
cloneable is not affected by changes in anotherCloneable
intArray and anotherIntArray have different references but the same content
intArray is not affected by changes in anotherIntArray
objArray and anotherObjArray have different references but the same content
objArray is not affected by changes in anotherObjArray
intMatrix and anotherIntMatrix have different references but the same content
intMatrix is affected by changes in anotherIntMatrix
"#,
    );
}

#[test]
fn should_convert_long_to_double_and_back() {
    assert_success(
        "samples.javacore.doubles.trivial.LongToDoubleAndBack",
        "2\n",
    );
}

#[test]
fn should_convert_to_string_and_back_slowtest() {
    utils::assert_success_with_utf8_output(
        "samples.javacore.strings.trivial.ToStringAndBack",
        r#"true
127
31999
ї
1999999999
999999999999
3.14
3.14
340282366920938463463374607431768211455
340282366920938463463374607431768211455.340282366920938463463374607431768211455
"#,
    );
}

#[test]
fn should_support_3d_arrays() {
    assert_success("samples.arrays.array3d.Array3D", "780\n360\n");
}

#[test]
fn should_support_abstract_classes() {
    assert_success("samples.inheritance.abstractclass.AbstractClass", "145\n");
}

#[test]
fn should_support_adding() {
    assert_success("samples.arithmetics.adder.ints.AdderInt", "55\n");
}

#[test]
fn should_support_adding_with_longs() {
    assert_success(
        "samples.arithmetics.adder.longs.AdderLong",
        "171798691900\n",
    );
}

#[test]
fn should_support_adding_with_negative_longs() {
    assert_success(
        "samples.arithmetics.addernegative.AdderNegativeLong",
        "-1990000000000000\n",
    );
}

#[test]
fn should_support_arrays() {
    assert_success("samples.arrays.array.ints.ArrayInt", "740\n");
}

#[test]
fn should_throw_for_invalid_array_access() {
    assert_success(
        "samples.arrays.bounds.ArrayIndexOutOfBounds",
        r#"primitive load negative: java.lang.ArrayIndexOutOfBoundsException
reference load at length: java.lang.ArrayIndexOutOfBoundsException
primitive store at length: java.lang.ArrayIndexOutOfBoundsException
reference store negative: java.lang.ArrayIndexOutOfBoundsException
null store: java.lang.NullPointerException
"#,
    );
}

#[test]
fn should_refuse_arrays_of_impossible_lengths() {
    // An array of less than no elements is a NegativeArraySizeException that says the length,
    // whichever of newarray, anewarray, multianewarray and Array.newInstance is asked for it, and
    // at whatever level of an array of arrays. An array longer than the longest there is, two
    // elements short of what an int counts, is an OutOfMemoryError whatever room the heap has;
    // unless an array without elements above it leaves it unmade. Output matches the reference
    // JVM.
    assert_success(
        "samples.arrays.sizes.ArraySizesExample",
        r#"new int[-1]: java.lang.NegativeArraySizeException: -1
new long[-7]: java.lang.NegativeArraySizeException: -7
new String[-5]: java.lang.NegativeArraySizeException: -5
new int[-2][]: java.lang.NegativeArraySizeException: -2
new int[3][-1]: java.lang.NegativeArraySizeException: -1
new int[0][-2]: java.lang.NegativeArraySizeException: -2
new int[-3][-1][5]: java.lang.NegativeArraySizeException: -3
Array.newInstance(int.class, -4): java.lang.NegativeArraySizeException: -4
Array.newInstance(String.class, -9): java.lang.NegativeArraySizeException: -9
new byte[Integer.MAX_VALUE]: java.lang.OutOfMemoryError: Requested array size exceeds VM limit
new long[Integer.MAX_VALUE - 1]: java.lang.OutOfMemoryError: Requested array size exceeds VM limit
new Object[Integer.MAX_VALUE]: java.lang.OutOfMemoryError: Requested array size exceeds VM limit
new int[Integer.MAX_VALUE][2]: java.lang.OutOfMemoryError: Requested array size exceeds VM limit
new int[2][Integer.MAX_VALUE]: java.lang.OutOfMemoryError: Requested array size exceeds VM limit
Array.newInstance(char.class, Integer.MAX_VALUE): java.lang.OutOfMemoryError: Requested array size exceeds VM limit
new int[0][Integer.MAX_VALUE]: an array of 0
new int[2][0][Integer.MAX_VALUE]: an array of 2
new int[0]: an array of 0
Array.newInstance(int.class, 0): an array of 0
"#,
    );
}

#[test]
fn should_call_a_handle_of_each_kind() {
    // A handle of each kind, called many times. Handles of members: static methods, with wide
    // arguments too; methods of an interface and of a class on objects of five classes, each
    // of which runs what its class has for the method; the method of the class above; a
    // constructor, a private method, and fields of an object and of a class. A member of an
    // object called on null throws a NullPointerException, with the member in its message for
    // a method of an interface and with no message otherwise. Handles with a form: with
    // arguments put in, bound to an object, with a filter, with arguments in another order,
    // with a test, and one that collects its arguments. A call site that changes its target,
    // and one that does not. The class of a static method is initialized at the first call of
    // its handle, once, and a class whose initializer throws fails each call as the reference
    // JVM has it. Output matches the reference JVM.
    assert_success(
        "samples.methodhandles.kinds.MethodHandleKindsExample",
        r#"static methods: 385258566586050
methods of an interface: circle/a circle ball/the ball square/a square ball/the ball circle/a circle 7100
methods of a class: circle ball Circle text 7 true true
the method of the class above: circle ball
no object: of an interface: Cannot invoke samples.methodhandles.kinds.MethodHandleKindsExample$Shape.name()String/invokeInterface with null receiver, of a class: null, bound: Cannot invoke samples.methodhandles.kinds.MethodHandleKindsExample$Shape.name()String/invokeInterface with null receiver; of an interface: Cannot invoke samples.methodhandles.kinds.MethodHandleKindsExample$Shape.name()String/invokeInterface with null receiver, of a class: null, bound: Cannot invoke samples.methodhandles.kinds.MethodHandleKindsExample$Shape.name()String/invokeInterface with null receiver
a constructor and fields: 40200 counter 199 200 20200
no object for a member: a private method: null, a field read: null, a field written: null
handles with a form: 66100 a a+b a+1+2+c empty full
call sites: 11 101 102 7 11
a class initialized by a handle: 1275 [the handle is there, Late is initialized]
a class that fails to initialize: ExceptionInInitializerError(no) NoClassDefFoundError NoClassDefFoundError [Failing is initialized]
"#,
    );
}

#[test]
fn should_find_each_of_many_classes_by_its_objects_and_its_mirror() {
    // Many classes at once: 800 classes of arrays, of eight types of elements and of one to a
    // hundred dimensions, so that the VM has more than a thousand classes. Each of them is
    // asked for by its objects and by its mirror in three rounds: the class of an array, its
    // component down to the element, its name, its superclass, and whether an object is one of
    // it. The classes that were there before are what they were, and a class that is loaded
    // after them has its methods called through handles. Output matches the reference JVM.
    assert_success(
        "samples.classes.many.ManyClassesExample",
        r#"classes of arrays: 800
right in three rounds: 2400 of 2400, 188700
the first and the last: [I String[] 147 [Lsamples.classes.many.ManyClassesExample$Shape;
older classes: Circle<Object Ball<Circle Point<Record Color<Enum String<Object Integer<Number int[]<Object Class<Object
instances: true true false true true true false
a class that came late: ManyClassesExample$1Late Object 99500
"#,
    );
}

#[test]
fn should_keep_the_frames_of_a_stack_trace_as_the_reference_jvm_does() {
    // The frames of a stack trace. A throwable keeps all its frames up to the newest 1,024: a
    // recursion of 0 to 1,500 calls tells. The frames on top that fill the trace in, and the
    // constructors of the classes of the throwable, are left out, and a method of another class
    // with the same name is not: an exception of three classes, one made by a method of its
    // class, one that fills in by itself, one with no stack trace, one made in a constructor of
    // another class and of another exception, one made in a lambda, and one filled in again
    // at another place. A trace tells the same when it is asked for after the frames are gone.
    // An exception of the VM starts at the instruction that failed, and has its helpful
    // message. Then the stack of this thread, and of another one. Output matches the reference
    // JVM.
    assert_success(
        "samples.exceptions.stacktrace.frames.StackTraceFramesExample",
        r#"frames kept, by the depth of the recursion: 0 -> 2, 1 -> 3, 29 -> 31, 30 -> 32, 31 -> 33, 32 -> 34, 100 -> 102, 1020 -> 1022, 1021 -> 1023, 1022 -> 1024, 1023 -> 1024, 1500 -> 1024
a trace of 42 frames: atDepth:98, atDepth:100, ..., atDepth:100, main
the newest frames of the deepest: atDepth:98 atDepth:100
a throwable: Main.main:134
an exception of three classes: Main.main:135
made by a method of its class: Derived.made:28 < Main.main:136
one that fills in by itself: Main.main:137
one with no stack trace: [0]
made in a constructor of another class: Holder.<init>:53 < Main.main:139
made in the constructor of an exception: Wrapping.<init>:62 < Main.main:140 | Main.main:140
made in a lambda: Main.lambda$main$0:142 < Main.main:143
filled in again: Main.main:146 | Main.main:148 | Helper.fillInStackTrace:69 < Main.main:150 | true
asked later: 2 3 4 5 6 Main.atDepth:98 < Main.atDepth:100 < Main.atDepth:100 < Main.main:156
of the VM: Main.sum:106 < Main.sum:108 < Main.sum:108 < Main.sum:108 < Main.main:167 | Cannot invoke "Object.hashCode()" because "<local1>" is null
of the VM, in main: Main.main:173 | Index 2 out of bounds for length 1
of this thread: Main.main:179
of another thread: Main.spin < Main.lambda$main$1
"#,
    );
}

#[test]
fn should_find_the_handler_of_an_exception_by_its_class() {
    // Which handler an exception goes to is asked of the class of the exception, for each
    // `catch` of a method. Exceptions of sixteen classes go through a try with ten handlers,
    // and to the same handlers in twenty later rounds. One class of exceptions goes to the
    // handler of the place where it is thrown, an exception goes through the frames of a
    // recursion whose handler takes one class only, and the exceptions that the VM throws
    // itself and that come out of methods of the JDK go to theirs. A method of 44,149 bytes of
    // code has a try with its handlers behind 44,000 of them, further than a number of 16 bits
    // with a sign tells, and 4,101 entries in its table. Four threads throw at once in a method
    // that is new to all of them. Output matches the reference JVM.
    assert_success(
        "samples.exceptions.handlersbyclass.ExceptionHandlersByClassExample",
        r#"the handler of each: Base to Base, Mid to Mid, Leaf to Leaf, Other to Exception, Unchecked to RuntimeException, Failure to Error, IllegalStateException to IllegalArgument|IllegalState, IllegalArgumentException to IllegalArgument|IllegalState, NumberFormatException to NumberFormatException, FileNotFoundException to IOException, UncheckedIOException to RuntimeException, NoSuchElementException to RuntimeException, ArithmeticException to RuntimeException, Throwable to Throwable, Exception to Exception, Error to Error
the same in each of 20 rounds: true
by the place: afMid(inner)Fe | abfcMid(outer)Fe | abfcdFBase(last) | abfcdFe
through six frames: Leaf by 6, Unchecked(from other at 1) by 6, Unchecked(unchecked) by 6, a Throwable: Failure by 6, a Throwable: Throwable by 6
of the VM, 0: NullPointerException
of the VM, 1: ArrayIndexOutOfBounds: Index 2 out of bounds for length 2
of the VM, 2: ClassCastException
of the VM, 3: ArrayStoreException
of the VM, 4: ArithmeticException: / by zero
of the VM, 5: NegativeArraySizeException: -1
of the VM, 6: NumberFormat
of the VM, 7: IndexOutOfBounds
of the VM, 8: RuntimeException: NoSuchElementException
of the VM, 9: StringIndexOutOfBounds
of the VM, 10: ReflectiveOperation: ClassNotFoundException
of the VM, 11: ArithmeticException: / by zero
of the VM, 12: nothing
and ten rounds more: 130
far: 1346 1442 1543 1644 1350
right handlers in four threads: 640
"#,
    );
}

#[test]
fn should_take_into_an_array_what_the_class_of_the_object_tells() {
    // What an array takes as an element is asked of the class of the object, for each type of
    // arrays: twenty types of arrays (of a class, of a class above it, of interfaces, of
    // arrays) and objects of twenty-two kinds, a `+` for an object that is taken and a `-` for
    // an `ArrayStoreException`. The answers are the same in each of five later rounds. Then
    // which fault of a store comes first, arrays made by reflection, by a copy and by a clone,
    // a list made an array, a copy of an array that stops at the element the target does not
    // take, and four threads that store at once into arrays of types that are new to all of
    // them. Output matches the reference JVM.
    assert_success(
        "samples.arrays.storebyclass.ArrayStoreByClassExample",
        r#"Object[]: ++++++++++++++++++++++
Shape[]: +++++--+---------+----
Round[]: ++---------------+----
Circle[]: ++---------------+----
Ball[]: -+---------------+----
Square[]: --++-------------+----
Line[]: ----+------------+----
Comparable[]: ----+-+-+++------+-+-+
Serializable[]: ---+--+-+++++++--+-+++
Cloneable[]: -----------++++--+----
CharSequence[]: --------+--------+-+--
Number[]: ---------++------+----
Enum[]: ------+----------+----
Record[]: -------+---------+----
Runnable[]: ---------------+-+----
Class[]: -----------------+--+-
Object[][]: ------------+++--+----
Shape[][]: -------------+---+----
int[][]: -----------+-----+----
Circle[][][]: --------------+--+----
the same in each of 5 rounds: true
a wrong class: ArrayStoreException: java.lang.String
a wrong class at a wrong index: ArrayIndexOutOfBoundsException: Index 2 out of bounds for length 2
a wrong class at an index below zero: ArrayIndexOutOfBoundsException: Index -1 out of bounds for length 2
a right class at a wrong index: ArrayIndexOutOfBoundsException: Index 5 out of bounds for length 2
no array: NullPointerException
null at a wrong index: ArrayIndexOutOfBoundsException: Index 2 out of bounds for length 2
null: taken
an array for a shape: ArrayStoreException: [Lsamples.arrays.storebyclass.ArrayStoreByClassExample$Shape;
an array of ints for an array of objects: ArrayStoreException: [I
what the array holds after these: [null, null]
an array made by reflection: taken, ArrayStoreException: samples.arrays.storebyclass.ArrayStoreByClassExample$Square
an array made by a copy: taken, ArrayStoreException: java.lang.Integer, CharSequence[]
a clone of an array: taken, ArrayStoreException: samples.arrays.storebyclass.ArrayStoreByClassExample$Line
a list to an array of strings: ArrayStoreException
the list without its number: [x, y]
a copy of objects into shapes: ArrayStoreException, after 3 elements
a copy of the first two into rounds: Circle Ball
a hundred copies: 100
stores of four threads: 340 taken, 2300 refused
"#,
    );
}

#[test]
fn should_throw_for_incompatible_array_store() {
    assert_success(
        "samples.arrays.store.ArrayStoreCheck",
        r#"same class ok [value, null]
subclass ok [null, 42]
null ok [null, old]
interface ok [task, null]
primitive array as Object ok [[1], null]
array as Cloneable ok [[1], null]
array as Serializable ok [[a], null]
nested array ok [[a], null]
covariant nested array ok [[7], null]
unrelated class -> java.lang.ArrayStoreException: java.lang.Integer [old, old]
not an interface implementor -> java.lang.ArrayStoreException: java.lang.String [null, null]
superclass into subclass array -> java.lang.ArrayStoreException: java.lang.Object [null, null]
primitive array as Object[] -> java.lang.ArrayStoreException: [I [null, null]
object into primitive arrays -> java.lang.ArrayStoreException: java.lang.String [null, null]
object into nested arrays -> java.lang.ArrayStoreException: java.lang.String [null, null]
array of wrong type -> java.lang.ArrayStoreException: [Ljava.lang.Number; [null, null]
out of bounds before type check -> java.lang.ArrayIndexOutOfBoundsException: Index 2 out of bounds for length 2 [null, null]
null array before type check -> java.lang.NullPointerException: Cannot store to object array because "<parameter1>" is null null
"#,
    );
}

#[test]
fn should_throw_class_cast_exception() {
    assert_success(
        "samples.casts.ClassCastCheck",
        r#"same class ok value
superclass ok 42
interface ok dog
null ok null
covariant array ok [dog]
array as Object[] ok [a]
array as Cloneable ok int[]
both in java.base -> class java.lang.Integer cannot be cast to class java.lang.String (java.lang.Integer and java.lang.String are in module java.base of loader 'bootstrap')
both application classes -> class samples.casts.ClassCastCheck$Dog cannot be cast to class samples.casts.ClassCastCheck$Cat (samples.casts.ClassCastCheck$Dog and samples.casts.ClassCastCheck$Cat are in unnamed module of loader 'app')
java.base to application -> class java.lang.String cannot be cast to class samples.casts.ClassCastCheck$Dog (java.lang.String is in module java.base of loader 'bootstrap'; samples.casts.ClassCastCheck$Dog is in unnamed module of loader 'app')
application to java.base -> class samples.casts.ClassCastCheck$Dog cannot be cast to class java.lang.Runnable (samples.casts.ClassCastCheck$Dog is in unnamed module of loader 'app'; java.lang.Runnable is in module java.base of loader 'bootstrap')
object arrays -> class [Ljava.lang.String; cannot be cast to class [Ljava.lang.Integer; ([Ljava.lang.String; and [Ljava.lang.Integer; are in module java.base of loader 'bootstrap')
primitive arrays -> class [I cannot be cast to class [J ([I and [J are in module java.base of loader 'bootstrap')
application array to java.base array -> class [Lsamples.casts.ClassCastCheck$Dog; cannot be cast to class [Ljava.lang.String; ([Lsamples.casts.ClassCastCheck$Dog; is in unnamed module of loader 'app'; [Ljava.lang.String; is in module java.base of loader 'bootstrap')
object to array -> class java.lang.String cannot be cast to class [I (java.lang.String and [I are in module java.base of loader 'bootstrap')
array to class -> class [I cannot be cast to class java.lang.String ([I and java.lang.String are in module java.base of loader 'bootstrap')
primitive array to Object[] -> class [I cannot be cast to class [Ljava.lang.Object; ([I and [Ljava.lang.Object; are in module java.base of loader 'bootstrap')
heap pollution -> class java.lang.Integer cannot be cast to class java.lang.String (java.lang.Integer and java.lang.String are in module java.base of loader 'bootstrap')
caught in the same frame: caught
"#,
    );
}

#[test]
fn should_check_types_of_unnamed_package_classes_starting_with_l() {
    assert_success(
        "LampCheck",
        r#"cast to superclass: true
instanceof: true
caught: LampCheck$LightOutException
class LampCheck$Light cannot be cast to class LampCheck$Lamp (LampCheck$Light and LampCheck$Lamp are in unnamed module of loader 'app')
"#,
    );
}

#[test]
fn should_tell_a_class_named_by_one_letter_from_a_primitive_type() {
    // Classes called `B`, `I` or `V`, as descriptors call `byte`, `int` and `void`: an object,
    // arrays, reflection, method handles and exceptions of them, next to the primitive types
    let args = ["-cp", "one_letter_names"];
    let reference = utils::run_reference_jvm(&args, "OneLetterNamesExample");
    utils::assert_with_all_args(
        &args,
        "OneLetterNamesExample",
        &[],
        &reference.stdout,
        &reference.stderr,
        ExecutionResult::Success,
        0,
        HashMap::default(),
    );
}

#[test]
fn should_support_arrays_with_longs() {
    assert_success("samples.arrays.array.longs.ArrayLong", "233646220932000\n");
}

#[test]
fn should_support_byte_operations() {
    assert_success(
        "samples.javacore.bytes.trivial.ByteOperations",
        r#"b1: -10
sum: 10
b1 < b2: true
b1++: -9
b1--: -10
b2++: 21
b2--: 20
bMax: 127
bMin: -128
overflow: -128
underflow: 127
narrowedValue: -126
andResult: 1
orResult: 7
xorResult: 6
notResult: -6
shiftedLeft: 16
shiftedRight: 4
shiftedRightUnsigned: 4
shiftedRightOfNegative: -4
shiftedRightUnsignedOfNegative: 2147483644
"#,
    );
}

#[test]
fn should_support_calculate_fibonacci_iteratively() {
    assert_success(
        "samples.arithmetics.fibonacci.iterative.FibonacciIterative",
        "55\n",
    );
}

#[test]
fn should_support_calculate_fibonacci_recursively() {
    assert_success(
        "samples.arithmetics.fibonacci.recursive.FibonacciRecursive",
        "55\n",
    );
}

#[test]
fn should_support_class_static_initialization() {
    assert_success(
        "samples.fields.staticinitialization.array.StaticInitializationArray",
        "257\n",
    );
}

#[test]
fn should_support_class_static_initialization_advanced() {
    assert_success(
        "samples.fields.staticinitialization.advanced.StaticInitializationAdvanced",
        "826\n",
    );
}

#[test]
fn should_support_class_static_initialization_circular() {
    assert_success(
        "samples.fields.staticinitialization.circular.StaticInitializationCircular",
        "700\n",
    );
}

#[test]
fn should_support_class_static_initialization_multiple_classes() {
    assert_success(
        "samples.fields.staticinitialization.chain.StaticInitializationChain",
        "350\n",
    );
}

#[test]
fn should_support_class_static_initialization_within_one_class() {
    assert_success(
        "samples.fields.staticinitialization.oneclass.StaticInitializationWithinOneClass",
        "100\n",
    );
}

#[test]
fn should_set_static_fields_from_their_constant_value_attribute() {
    assert_success(
        "samples.fields.staticinitialization.constants.StaticConstantFieldsExample",
        r#"BOOLEAN = true
BYTE = -128
CHAR = 65535
SHORT = -32768
INT = -2147483648
LONG = -9223372036854775808
FLOAT = 3.4028235E38
DOUBLE = 4.9E-324
STRING = "constant"
EMPTY_STRING = ""
NOT_A_CONSTANT = 42
Same instance as the literal: true
InterfaceConstants.LIMIT = 100
InterfaceConstants.NAME = "interface constant"
Seen by its own initializer = 42
Seen by the superclass initializer = 7
"#,
    );
}

#[test]
fn should_support_extreme_stack_operations() {
    assert_success(
        "samples.arithmetics.extremestack.ints.ExtremeStackInt",
        "528\n",
    );
}

#[test]
fn should_support_extreme_stack_operations_with_longs() {
    assert_success(
        "samples.arithmetics.extremestack.longs.ExtremeStackLong",
        "454\n",
    );
}

#[test]
fn should_support_inherited_implementations_interfaces() {
    assert_success(
        "samples.inheritance.interfaces.inheritedimplementation.InheritedImplementationInterface",
        "-200\n",
    );
}

#[test]
fn should_support_inherited_instance_fields() {
    assert_success(
        "samples.inheritance.instancefield.InheritanceInstanceField",
        "128\n",
    );
}

#[test]
fn should_mean_the_same_field_in_instances_of_every_subclass() {
    // An instruction that reads or writes a field meets instances of the class it names and of
    // those below it, some of which declare a field of the same name again, and means the same
    // field in each: a Parent's count and name in a GrandChild that has its own, read as a
    // Parent's. The methods are run on the three classes by turns, and a few thousand times, so
    // that the field each instruction found the first time is the right one every time after.
    // Fields of every width, a null object, and writes as well as reads. Output matches the
    // reference JVM.
    assert_success(
        "samples.fields.subclasses.FieldsOfSubclassesExample",
        r#"Parent as a Parent: 1 10 parent 0.5 true p
Child as a Parent: 1 10 parent 0.5 true p
Child as a Child: child 20 1 10
GrandChild as a Parent: 1 10 parent 0.5 true p
GrandChild as a Child: child 20 1 10
GrandChild as itself: grandchild 3 7 1.5 20 true
Parent as a Parent: 2 -4999999990 parent1 1.0 false 1
Child as a Parent: 2 -4999999990 parent1 1.0 false 1
Child as a Child: child+1 21 2 -4999999990
GrandChild as a Parent: 2 -4999999990 parent1 1.0 false 1
GrandChild as a Child: child+1 21 2 -4999999990
GrandChild as itself: GRANDCHILD 30 8 2.5 21 false
Parent in the end: 4 -14999999990 parent12 2.0 true 2
Child in the end: 4 -14999999990 parent12 2.0 true 2
GrandChild in the end: 4 -14999999990 parent12 2.0 true 2
GrandChild in the end: child+1+2 23 4 -14999999990 | GRANDCHILD 300 10 4.5 23 true
summed over three thousand rounds: -44998496956500
of no object: NullPointerException
into no object: NullPointerException
"#,
    );
}

#[test]
fn should_support_inherited_static_fields() {
    assert_success(
        "samples.inheritance.staticfield.InheritanceStaticField",
        "128\n",
    );
}

#[test]
fn should_support_interface_and_abstract_class() {
    assert_success(
        "samples.inheritance.interfaceandabstractclass.InterfaceAndAbstractClass",
        "36630\n",
    );
}

#[test]
fn should_support_native_call_on_system_array_copy() {
    assert_success(
        "samples.nativecall.system.NativeCallSystemArrayCopy",
        r#"=== POSITIVE CASES ===
positive_intArrayCopy: [1, 2, 20, 30, 40]
positive_longArrayCopy: [1, 2, 128849018920, 214748364860, 300647710800, 6]
positive_overlappingInt: [10, 10, 20, 30, 40, 50]
positive_overlappingLong: [42949672980, 42949672980, 128849018920, 214748364860, 300647710800, 386547056740]
positive_upcasting: [10, 20, 30]
positive_runtimeCompatible: [3.14, 2.71, 1.41]
=== NEGATIVE CASES ===
negative_nullSrc: java.lang.NullPointerException
negative_nullDest: java.lang.NullPointerException
negative_srcNotArray: java.lang.ArrayStoreException: arraycopy: source type java.lang.String is not an array
negative_destNotArray: java.lang.ArrayStoreException: arraycopy: destination type java.lang.Long is not an array
negative_srcPrimitive_destReference: java.lang.ArrayStoreException: arraycopy: type mismatch: can not copy long[] into object array[]
negative_srcReference_destPrimitive: java.lang.ArrayStoreException: arraycopy: type mismatch: can not copy object array[] into long[]
negative_differentPrimitiveTypes: java.lang.ArrayStoreException: arraycopy: type mismatch: can not copy long[] into int[]
negative_incompatibleReferences: java.lang.ArrayStoreException: arraycopy: element type mismatch: can not cast one of the elements of java.lang.Number[] to the type of the destination array, java.lang.Double destination after copying: [3.0, 2.0, 1.41]
negative_srcPosNegative: java.lang.ArrayIndexOutOfBoundsException: arraycopy: source index -1 out of bounds for long[3]
negative_destPosNegative: java.lang.ArrayIndexOutOfBoundsException: arraycopy: destination index -1 out of bounds for long[3]
negative_lengthNegative: java.lang.ArrayIndexOutOfBoundsException: arraycopy: length -1 is negative
negative_srcPosPlusLengthTooBig: java.lang.ArrayIndexOutOfBoundsException: arraycopy: last source index 4 out of bounds for long[3]
negative_destPosPlusLengthTooBig: java.lang.ArrayIndexOutOfBoundsException: arraycopy: last destination index 4 out of bounds for long[3]
"#,
    );
}

#[test]
fn should_call_a_handle_by_the_types_of_the_place_that_calls_it() {
    // MethodHandle.invoke goes as invokeExact does where the call is written with the types of
    // the handle, and by handle.asType(the types of the call) where it is not. The fixture
    // has calls that box and unbox, that widen a primitive, that cast an object as the call
    // goes, that drop a result or have one where the method has none, and that collect their
    // last arguments for a method with a variable number of them; one place that calls
    // handles of five types; calls that cannot be converted, each refused with the message
    // of the reference JVM; invokeWithArguments, which converts in the same way; and
    // invokeExact with other types than the handle has, which is refused with both types told.
    assert_success(
        "samples.methodhandles.invoke.MethodHandleInvokeExample",
        r#"exact: 42, hello there, 5
boxes: 8 10 Integer 12 Integer 8
  into an Object: Integer 7, Long 8, Character c, Float 1.5, Boolean true, String text, null
wider: 7 98 30 4.5 4.611686018427388E18 0.25
cast: hello cast, hello cast
  an Integer for a String: ClassCastException
  null for an int: NullPointerException
results: 100 14.0 null 0 third
collected: [a-b-c] [] [one] [1, 2.5, c, null, true]
  an array: [x|y] [single] [p|q] [r]
  of ints: 0 1 3 5 4
  Arrays.asList: [] [one] [1, 2, 3] true
  of a fixed number: [m/n] false
  three for two: cannot convert MethodHandle(String,Object[])String to (String,String,String)String
one place: Integer 10; 20; 5.0; [10]; 1; Integer 11; 22; 5.5; [11]; 1;
refused, two for one: cannot convert MethodHandle(int)int to (int,int)Object
refused, none for one: cannot convert MethodHandle(int)int to ()Object
refused, a long for an int: cannot convert MethodHandle(int)int to (long)Object
refused, an int of a long: cannot convert MethodHandle(long,long)long to (int,int)int
refused, a String for an int: cannot convert MethodHandle(int)int to (String)Object
refused, a String of an int: cannot convert MethodHandle(int)int to (int)String
refused, no handle: NullPointerException
and then: 16 18
with arguments: 42 [u_v_3] hello list [w:x]
exactly, a box for an int: handle's method type (int)int but found (Integer)int
exactly, a long of an int: handle's method type (int)int but found (int)long
exactly, an Object of an int: handle's method type (int)int but found (int)Object
exactly, nothing of an int: handle's method type (int)int but found (int)void
exactly, two for one: handle's method type (int)int but found (int,int)int
exactly, three for two: handle's method type (String,Object[])String but found (String,String,String)String
exactly, a String[] for an Object[]: handle's method type (String,Object[])String but found (String,String[])String
exactly, one place: 42 refused 42 refused
exactly: 10 [a-b]
"#,
    );
}

#[test]
fn should_find_a_class_of_arrays_by_its_name() {
    // Class.forName takes the name of a class of arrays as Class.getName gives it: [I, [[D,
    // [Ljava.lang.String;. A class loader loads no such class: the VM makes it, once the
    // loader has found the class of the elements, which is not initialized for it. The
    // fixture finds arrays of each primitive type, of classes of the JDK and of the program,
    // by the loader of the program, by the platform loader and by no loader; a class whose
    // initializer prints stays quiet until it is asked for itself; every class of arrays is
    // found again by the name that it gives. Then come 44 names that are refused, each
    // with the message of the reference JVM: a name that is no descriptor, a class that is
    // not there, a name with a slash, the letter of a primitive type, 256 dimensions.
    assert_success(
        "samples.reflection.arrays.byname.ClassOfArraysByNameExample",
        r#"[Z: true
[B: true
[S: true
[C: true
[I: true
[F: true
[J: true
[D: true
[[I: true
[[[J: true
  it is the class of arrays: true int [I int[] java.lang.Object
[Ljava.lang.String;: true
[[Ljava.lang.Object;: true
[Ljava.util.Map$Entry;: true
a class of the program: true
  twice: true
an interface of the program: true
a class not used yet: [Ljava.util.concurrent.CopyOnWriteArraySet; java.util.concurrent.CopyOnWriteArraySet
by the loader of the program: true
  of a class of the program: true
by the platform loader: true
  of a class of the JDK: true
by no loader: true
  of a class of the JDK: true
loadClass: ClassNotFoundException [I
the class of arrays of Loud: Loud
and of arrays of arrays: 68
an array of it: 2
  Loud is initialized
now the class itself: Loud
by the name that the class gives: true true true true true true
255 dimensions: 256
'[': ClassNotFoundException [
'[[': ClassNotFoundException [[
'[L': ClassNotFoundException [L
'[L;': ClassNotFoundException [L;
'[Ljava.lang.String': ClassNotFoundException [Ljava/lang/String
'[java.lang.String;': ClassNotFoundException [java/lang/String;
'[Ljava.lang.String;;': ClassNotFoundException [Ljava/lang/String;;
'[Ljava.lang.String;x': ClassNotFoundException [Ljava/lang/String;x
'[X': ClassNotFoundException [X
'[V': ClassNotFoundException [V
'[II': ClassNotFoundException [II
'[I;': ClassNotFoundException [I;
'[i': ClassNotFoundException [i
'[Lint;': ClassNotFoundException int
'[LI;': ClassNotFoundException I
'[[': ClassNotFoundException [[
'[Ljava/lang/String;': ClassNotFoundException [Ljava/lang/String;
'[L[I;': ClassNotFoundException [L[I;
'[Lno.such.Class;': ClassNotFoundException no.such.Class
'[[Lno.such.Class;': ClassNotFoundException no.such.Class
'I': ClassNotFoundException I
'Z': ClassNotFoundException Z
'V': ClassNotFoundException V
'int': ClassNotFoundException int
'int[]': ClassNotFoundException int[]
'java.lang.String[]': ClassNotFoundException java/lang/String[]
'Ljava.lang.String;': ClassNotFoundException Ljava/lang/String;
'': ClassNotFoundException 
' [I': ClassNotFoundException  [I
'[I ': ClassNotFoundException [I 
'[LJ;': ClassNotFoundException J
'[[LV;': ClassNotFoundException V
'[[[...257': ClassNotFoundException 257
'[[[...274': ClassNotFoundException 274
by no loader '[X': ClassNotFoundException [X
by no loader 'no.such.Class': ClassNotFoundException no/such/Class
by no loader 'I': ClassNotFoundException I
by no loader '[LI;': ClassNotFoundException [LI;
by no loader 'java.lang.String[]': ClassNotFoundException java/lang/String[]
by no loader 'java/lang/String': ClassNotFoundException java/lang/String
'java/lang/String': ClassNotFoundException java/lang/String
'no.such.Class': ClassNotFoundException no.such.Class
by no loader '[Lno.such.Class;': ClassNotFoundException [Lno/such/Class;
by no loader '[Ljava.lang.String': ClassNotFoundException [Ljava/lang/String
no name: NullPointerException
"#,
    );
}

#[test]
fn should_make_an_array_of_many_dimensions_by_reflection() {
    // Array.newInstance(Class, int...) makes an array of arrays whose type is known only as
    // the program runs. The fixture makes them of each primitive type, of classes, of an
    // interface and of an enum; on top of a component type that is a type of arrays itself,
    // where the innermost arrays are not made; with lengths of zero, which leave the arrays
    // below them unmade; with one dimension, which is the type that the one-length
    // Array.newInstance makes; and with the 255 dimensions that an array can have. Then it
    // gives both of them what they refuse, as the reference JVM does and in its order: no
    // component type, no dimensions, void, a dimension below zero, and too many dimensions.
    assert_success(
        "samples.reflection.arrays.manydimensions.ArrayOfManyDimensionsByReflectionExample",
        r#"int, 2 by 3: [[0, 0, 0], [0, 0, 7]] [[I
rows of their own: true
long, 2 by 1 by 2: [[[0, 0]], [[0, -9223372036854775808]]] [[[J
boolean: [[false, false]] [[Z
byte: [[0], [0]] [[B
short: [[0]] [[S
char: 2
float: [[0.0, 0.0], [0.0, 0.0]] [[F
double: [[0.0, 0.0, 0.0]] [[D
String, 2 by 2: [[null, set], [null, null]] [[Ljava.lang.String;
Object, 1 by 2 by 1: 1 2 1 true
an interface: [[null], [null]] [[Lsamples.reflection.arrays.manydimensions.ArrayOfManyDimensionsByReflectionExample$Shape;
an enum: [[GREEN, null]] [[Lsamples.reflection.arrays.manydimensions.ArrayOfManyDimensionsByReflectionExample$Color;
Integer: [[], [], []] [[Ljava.lang.Integer;
an Integer[] among the String[]: [Ljava.lang.Integer;
int[], 2 by 2: [[null, null], [null, null]] [[[I
  with a row: [[null, null], [[5], null]] [[[I
String[][], 1 by 1: [[null]] [[[[Ljava.lang.String;
double[], 3: [null, null, null] [[D
0 by 7: [] [[D
2 by 0 by 5: [[], []] [[[Ljava.lang.String;
2 by 2 by 0: [[[], []], [[], []]] [[[I
0: [] [Lsamples.reflection.arrays.manydimensions.ArrayOfManyDimensionsByReflectionExample$Shape;
one dimension, of the two: true
one dimension: [0, 0, 0, 0] [J
one dimension of arrays, of the two: true
of the type that the program has: true
255 dimensions: 256 [[[[[I
  levels of arrays of arrays: 254 1
254 on top of int[]: 256
no component type: NullPointerException null
no dimensions: NullPointerException null
neither: NullPointerException null
no dimension: IllegalArgumentException null
void: IllegalArgumentException null
void, with a dimension below zero: NegativeArraySizeException -2
a dimension below zero: NegativeArraySizeException -3
the first dimension below zero: NegativeArraySizeException -1
below zero after a zero: NegativeArraySizeException -5
the least int: NegativeArraySizeException -2147483648
256 dimensions: IllegalArgumentException null
256 dimensions, one below zero: IllegalArgumentException null
255 on top of int[]: IllegalArgumentException null
255 on top of int[], one below zero: NegativeArraySizeException -9
1 on top of 255: IllegalArgumentException null
one length, void: IllegalArgumentException null
one length below zero, void: NegativeArraySizeException -1
one length, no component type: NullPointerException null
one length below zero, no component type: NullPointerException null
one length, on top of 255: IllegalArgumentException null
"#,
    );
}

#[test]
fn should_copy_arrays_by_the_types_of_the_two_arrays() {
    // System.arraycopy goes by the types of its two arrays, with no name read: arrays of one
    // type, and an array of Object with any other, are copied by the lot, each element at
    // once; so are two types of which one takes all that the other has, which is found out
    // the first time and kept. Anything else is copied reference by reference as far as the
    // references fit, and the first that does not fit is refused with one of the two messages
    // of HotSpot. The fixture copies arrays of each primitive type, an array onto itself up
    // and down for each size of element, arrays of references and of arrays, and makes the
    // copies that the types or the bounds refuse. A clone of an array is such a copy too.
    assert_success(
        "samples.arrays.copy.bytypes.ArrayCopyByTypesExample",
        r#"boolean: [false, false, false, true, true, false, false]
byte: [0, -128, -1, 0, 1, 127, 0]
short: [0, 1, 32767, 0, 0, 0, 0]
char: [0, 97, 233, 20013, 65535, 122]
int: [-2147483648, -1, 0, 1, 2147483647]
float: [0.0, 0.0, -0.0, 1.4E-45, 1.5, NaN]
long: [0, -9223372036854775808, -1, 0, 72623859790382856, 9223372036854775807]
double: [3.141592653589793, NaN, 0.0, 0.0, 0.0]
no element: [-2147483648, -1, 0, 1, 2147483647]
bytes up by one: [1, 1, 2, 3, 4, 5, 6, 7, 8, 9]
bytes down by three: [3, 4, 5, 6, 7, 8, 9, 7, 8, 9]
chars up by four: abcdabcdef
chars down by one: bcdabcdeff
ints up by one: [1, 2, 3, 3, 4, 5, 6, 7, 8, 9]
ints down by five: [5, 6, 7, 8, 9, 5, 6, 7, 8, 9]
ints onto themselves: [5, 6, 7, 8, 9, 5, 6, 7, 8, 9]
longs up by two: [1, 2, 1, 2, 3, 4, 5, 6, 7, 8]
longs down by one: [1, 1, 2, 3, 4, 5, 6, 7, 8, 8]
strings up by one: [a, a, b, c, d, e]
strings down by two: [b, c, d, e, d, e]
out and in: [o, q, r, s, null, null]
String[] to String[]: [null, one, two, null, four]
String[] to Object[]: [one, two, null, four]
to the type above, round 0: [one, two, null, four] [one, two, null, four] [1, 2, 3] [circle, null]
to the type above, round 1: [one, two, null, four] [one, two, null, four] [1, 2, 3] [circle, null]
to the type above, round 2: [one, two, null, four] [one, two, null, four] [1, 2, 3] [circle, null]
to the type below, round 0: [x, null, z] [circle, circle, null]
to the type below, round 1: [x, null, z] [circle, circle, null]
to the type below, round 2: [x, null, z] [circle, circle, null]
a square among the circles, round 0: [circle, circle, null, null] arraycopy: element type mismatch: can not cast one of the elements of samples.arrays.copy.bytypes.ArrayCopyByTypesExample$Shape[] to the type of the destination array, samples.arrays.copy.bytypes.ArrayCopyByTypesExample$Circle
a square among the circles, round 1: [circle, circle, null, null] arraycopy: element type mismatch: can not cast one of the elements of samples.arrays.copy.bytypes.ArrayCopyByTypesExample$Shape[] to the type of the destination array, samples.arrays.copy.bytypes.ArrayCopyByTypesExample$Circle
nulls of another type: [null, null, null]
an Integer among the strings: [null, null, null] arraycopy: type mismatch: can not copy java.lang.Integer[] into java.lang.String[]
int[][] to int[][]: [[1, 2], [3], null, []] true
int[][] to Object[]: [[1, 2], [3], null, []]
int[][] to Cloneable[]: [[1, 2], [3], null, []]
Object[] to int[][]: [[5], null, [6, 7]]
String[][] to the types above: [[a, b], [c]] [[a, b], [c]]
a long[] among the int[]: [[8], null, [6, 7]] arraycopy: element type mismatch: can not cast one of the elements of java.lang.Object[] to the type of the destination array, [I
no source: NullPointerException null
no destination: NullPointerException null
a source that is no array: ArrayStoreException arraycopy: source type java.lang.String is not an array
a destination that is no array: ArrayStoreException arraycopy: destination type samples.arrays.copy.bytypes.ArrayCopyByTypesExample$Circle is not an array
neither is an array: ArrayStoreException arraycopy: source type java.lang.Integer is not an array
int[] to long[]: ArrayStoreException arraycopy: type mismatch: can not copy int[] into long[]
short[] to char[]: ArrayStoreException arraycopy: type mismatch: can not copy short[] into char[]
byte[] to boolean[]: ArrayStoreException arraycopy: type mismatch: can not copy byte[] into boolean[]
float[] to int[]: ArrayStoreException arraycopy: type mismatch: can not copy float[] into int[]
int[] to Integer[]: ArrayStoreException arraycopy: type mismatch: can not copy int[] into object array[]
Object[] to int[]: ArrayStoreException arraycopy: type mismatch: can not copy object array[] into int[]
int[][] to int[]: ArrayStoreException arraycopy: type mismatch: can not copy object array[] into int[]
int[] to int[][]: ArrayStoreException arraycopy: type mismatch: can not copy int[] into object array[]
a source index below zero: ArrayIndexOutOfBoundsException arraycopy: source index -1 out of bounds for int[3]
a destination index below zero: ArrayIndexOutOfBoundsException arraycopy: destination index -2 out of bounds for object array[3]
a length below zero: ArrayIndexOutOfBoundsException arraycopy: length -1 is negative
past the end of the source: ArrayIndexOutOfBoundsException arraycopy: last source index 4 out of bounds for char[3]
past the end of the destination: ArrayIndexOutOfBoundsException arraycopy: last destination index 4 out of bounds for object array[3]
no element, past the end: ArrayIndexOutOfBoundsException arraycopy: last source index 4 out of bounds for int[3]
int[] to long[], below zero: ArrayStoreException arraycopy: type mismatch: can not copy int[] into long[]
clones: [1, -2, 3] [x, y] [9223372036854775807, 2] [1.25, NaN] [s, null] [[1], [2, 3]] String[] int[][] 0
many bytes: 7362217391628105863 0 100 111 0
many bytes, onto themselves: -6335710400388249423
"#,
    );
}

use crate::utils::ExecutionResult::Success;
use crate::utils::{
    assert_failure, assert_file_with_args, assert_success_with_args, assert_success_with_stderr,
    get_file_separator, get_os_name, get_output, get_output_with_raw_args, get_path_separator,
    is_bigendian, line_ending, map_library_name, tmp_file, ExecutionResult,
};
use itertools::Itertools;
use regex::Regex;
use rstest::rstest;
use serde_json::Value;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tempfile::NamedTempFile;

#[test]
fn should_tell_a_time_after_the_start_of_the_vm_the_first_time_it_is_asked() {
    // `System.nanoTime()` counts from when the VM started, and so tells a time above zero from
    // its first call on. Counted from that call, it told zero where the clock had not ticked
    // between two readings of it, which that of Windows, of a hundred nanoseconds a tick, may
    // not have.
    assert_success(
        "samples.system.nanotime.NanoTimeFirstCallExample",
        "the first time told is after the start of the VM: true, and the next is not before it: true\n",
    );
}

#[test]
fn should_support_native_call_on_system_current_time() {
    let start = SystemTime::now();
    let since_the_epoch = start
        .duration_since(UNIX_EPOCH)
        .expect("Time went backwards");
    let expected_millis = since_the_epoch.as_millis() as i64;

    let launch = Instant::now();
    let output = get_output("samples.nativecall.system.NativeCallSystemCurrentTimeMillis");
    let run_nanos = launch.elapsed().as_nanos() as i64;
    let json: Value = serde_json::from_str(&output).expect("Output is not valid JSON");

    let actual_millis = json["currentTimeMillis"]
        .as_i64()
        .expect("currentTimeMillis is not an integer");
    let actual_nanos = json["nanoTime"]
        .as_i64()
        .expect("nanoTime is not an integer");

    let timeout_mins = 10;
    let timeout_millis = Duration::from_secs(timeout_mins * 60).as_millis() as i64;
    assert!((expected_millis..expected_millis + timeout_millis).contains(&actual_millis));
    // nanoTime counts from a fixed point the VM takes during this run
    assert!((0..=run_nanos).contains(&actual_nanos));
    assert_eq!(json["nanoTimeMonotonic"], true);
    assert_eq!(json["nanoTimeMeasuresSleep"], true);
}

#[test]
fn should_read_wall_clock_through_java_time() {
    assert_success(
        "samples.nativecall.system.wallclock.WallClockExample",
        r#"Instant.now() agrees with currentTimeMillis: true
Clock.systemUTC() agrees with currentTimeMillis: true
"#,
    );
}

#[test]
fn should_load_the_same_constant_each_time() {
    // What `ldc`, `ldc_w` and `ldc2_w` load from the constant pool of a class: ints, floats,
    // longs and doubles with every bit of them, strings and classes. A constant is the same
    // each time it is loaded: in a loop, in another method, in a lambda, and for eight threads
    // that load it at once, which all get one string and one class. A string is one object
    // wherever it is written, each class has its own constants, and a class with more
    // constants than one byte counts loads them by the wide instruction. Output matches the
    // reference JVM.
    assert_success(
        "samples.javacore.constantloads.ConstantLoadsExample",
        r#"ints: 100000 -2147483648 2147483647 2147418113 -32769
floats: 1.5 -0.0 1.4E-45 3.4028235E38 3.4E38 -Infinity 7fc00000
longs: 123456789012345 -9223372036854775808 9223372036854775807 4294967296 4294967295 -2
doubles: 3.141592653589793 -0.0 4.9E-324 1.7976931348623157E308 1.0E-300 -Infinity 7ff8000000000000
a thousand rounds: 4001035000000 1.0
three hundred words: 2100
one string in three classes: true true true
a string that was made: false true true
classes: true true false [I String[][] true true
of two classes: 1000001 2000002 5000000001 6000000002 of the first, of the second, a default name, a name of its own, marked in the initializer
three hundred ints, and some of the texts: 30313950 102093 t0 t17 t34 t51 t68 t85 t102 t119 true
a lambda: in a lambda 7000010 8000000011 7.5 0.375
eight threads, the same string and class for all: true 40036000630000
"#,
    );
}

#[test]
fn should_make_a_float_of_its_bits() {
    // Float.intBitsToFloat gives the float that has the bits, a zero with its sign, an
    // infinity and a NaN among them, and the bits come back as they went in, those of a NaN
    // with bits of its own too. The JDK goes by it for the neighbours of a float (Math.nextUp,
    // ulp, scalb), for a float of sixteen bits, for a random float, and to read a float from a
    // stream and from a buffer. Output matches the reference JVM.
    assert_success(
        "samples.javacore.floatbits.FloatBitsExample",
        r#"of the bits: 0.0 -0.0 1.0 -1.5 Infinity -Infinity NaN 1.4E-45 1.1754942E-38 1.1754944E-38 3.4028235E38 3.1415927
there and back: 7fc12345 ffc00001 80000001 12345678 cafebabe
a NaN is one whatever its bits: true 7fc00000
of a thousand patterns, the same there and back: 1000
the neighbours of one: 1.0000001 0.99999994 1.0000001 1.1920929E-7
at the ends: Infinity 1.4E-45 -1.4E-45 2.028241E31
scaled and signed: 12.0 1.4E-45 -2.5 -1.0 10
of sixteen bits: 1.0 -2.0 Infinity 3e00
the least and the greatest: -0.0 0.0 NaN
random: 0.7308782 0.7275637
read from a stream: 1.5 -0.0 NaN 3.4028235E38
read from a buffer: 7.75 2.5 -1.25 2.5
parsed and printed: 1.1754944E-38 3.0 0x1.8p0 Infinity 1.401298464324817E-45
"#,
    );
}

#[test]
fn should_support_operations_with_floats() {
    assert_success(
        "samples.arithmetics.operations.floats.FloatOperations",
        r#"3.4028235E38
3.4028235E38
0.0
1.7108213E8
1.5857277E30
NaN
-1.989E30
1.0
Infinity
0.0
Infinity
NaN
"#,
    );
}

#[test]
fn should_support_operations_with_doubles() {
    assert_success(
        "samples.arithmetics.operations.doubles.DoubleOperations",
        r#"1.7E308
1.7E308
0.0
8.547008547008547E277
1.338773289334918E30
NaN
-1.989E30
9.32579185520362E-74
Infinity
NaN
"#,
    );
}

#[test]
fn should_support_strings_concat_inline() {
    assert_success(
        "samples.javacore.strings.concat.trivial.StringConcatInline",
        "112788\n",
    );
}

#[test]
fn should_support_advanced_strings_concat() {
    utils::assert_success_with_utf8_output(
        "samples.javacore.strings.concat.advanced.StringConcatTest",
        r#"Compile-time constant folding: Hello, World!
Concatenation with primitives: Value: 42, Pi: 3.14, Flag: true, Letter: ☺
Concatenation in loop: 01234
Concatenation with null: null test
Concatenation with custom object: Result: CustomObject
Concatenation with final variables: foobar
Concatenation with multiple plus: abcde
Compile-time constant folding passed: true
"#,
    );
}

#[test]
fn should_support_strings_cpool_advanced() {
    assert_success(
        "samples.javacore.strings.cpool.advanced.StringPoolAdvanced",
        r#"str1 and str2 have the same reference
str1 and str3 have different references
str1 and str3 have the same content
str1 and str5 have the same reference
str1 and str4 have the same reference
str1 and str6 have the same reference
str1 and str7 have different references but the same content
"#,
    );
}

#[test]
fn should_support_subtraction() {
    assert_success("samples.arithmetics.sub.ints.SubInts", "-999\n");
}

#[test]
fn should_support_subtraction_with_doubles() {
    assert_success(
        "samples.arithmetics.sub.doubles.SubDoubles",
        "-8.76543211E200\n",
    );
}

#[test]
fn should_support_subtraction_with_floats() {
    assert_success("samples.arithmetics.sub.floats.SubFloats", "-998.9\n");
}

#[test]
fn should_support_subtraction_with_longs() {
    assert_success("samples.arithmetics.sub.longs.SubLongs", "-1000000000\n");
}

#[test]
fn should_support_trivial_cast() {
    assert_success("samples.javacore.cast.trivial.TrivialCast", "1337\n");
}

#[test]
fn should_support_trivial_concurrent_hash_maps() {
    assert_success(
        "samples.javabase.util.concurrent.hashmap.trivial.TrivialConcurrentHashMap",
        "97\n",
    );
}

#[test]
fn should_support_trivial_hashmaps() {
    assert_success(
        "samples.javabase.util.hashmap.trivial.TrivialHashMap",
        "1\n",
    );
}

#[test]
fn should_support_trivial_interfaces() {
    assert_success(
        "samples.inheritance.interfaces.trivial.TrivialInterface",
        "-200\n",
    );
}

#[test]
fn should_support_trivial_properties() {
    assert_success(
        "samples.javabase.util.properties.trivial.PropertiesTrivial",
        "60\n",
    );
}

#[test]
fn should_support_trivial_reflection() {
    assert_success(
        "samples.reflection.trivial.TrivialReflection",
        r#"Class: class java.lang.Class
  modifiers: 17
  isPrimitive: false
  isArray: false
  isInterface: false
  isEnum: false
  isAnnotation: false
  isSynthetic: false
  isRecord: false
  isEnumeration: false
Class: class java.lang.Object
  modifiers: 1
  isPrimitive: false
  isArray: false
  isInterface: false
  isEnum: false
  isAnnotation: false
  isSynthetic: false
  isRecord: false
  isEnumeration: false
Class: class samples.reflection.trivial.Examinee
  modifiers: 1024
  isPrimitive: false
  isArray: false
  isInterface: false
  isEnum: false
  isAnnotation: false
  isSynthetic: false
  isRecord: false
  isEnumeration: false
Class: interface samples.reflection.trivial.ExamineeInterface
  modifiers: 1536
  isPrimitive: false
  isArray: false
  isInterface: true
  isEnum: false
  isAnnotation: false
  isSynthetic: false
  isRecord: false
  isEnumeration: false
Class: class samples.reflection.trivial.Rcd
  modifiers: 16
  isPrimitive: false
  isArray: false
  isInterface: false
  isEnum: false
  isAnnotation: false
  isSynthetic: false
  isRecord: true
  isEnumeration: false
Class: class samples.reflection.trivial.Enm
  modifiers: 16400
  isPrimitive: false
  isArray: false
  isInterface: false
  isEnum: true
  isAnnotation: false
  isSynthetic: false
  isRecord: false
  isEnumeration: true
Class: int
  modifiers: 1041
  isPrimitive: true
  isArray: false
  isInterface: false
  isEnum: false
  isAnnotation: false
  isSynthetic: false
  isRecord: false
  isEnumeration: false
Class: class samples.reflection.trivial.TrivialReflection$PrivateStaticNested
  modifiers: 10
  isPrimitive: false
  isArray: false
  isInterface: false
  isEnum: false
  isAnnotation: false
  isSynthetic: false
  isRecord: false
  isEnumeration: false
Class: class samples.reflection.trivial.TrivialReflection$ProtectedInner
  modifiers: 4
  isPrimitive: false
  isArray: false
  isInterface: false
  isEnum: false
  isAnnotation: false
  isSynthetic: false
  isRecord: false
  isEnumeration: false
Class: class samples.reflection.trivial.TrivialReflection$PackagePrivateStaticNested
  modifiers: 24
  isPrimitive: false
  isArray: false
  isInterface: false
  isEnum: false
  isAnnotation: false
  isSynthetic: false
  isRecord: false
  isEnumeration: false
"#,
    );
}

#[test]
fn should_support_trivial_reflection_with_primitives() {
    assert_success(
        "samples.reflection.trivial.synthetic.classes.SyntheticPrimitiveClasses",
        r#"==== int ====
Name: int
Type name: int
Simple name: int
Modifiers: 1041 (public abstract final)
isPrimitive: true
isSynthetic: false
Package: null
Declaring class: null
Wrapper type: class java.lang.Integer

==== double ====
Name: double
Type name: double
Simple name: double
Modifiers: 1041 (public abstract final)
isPrimitive: true
isSynthetic: false
Package: null
Declaring class: null
Wrapper type: class java.lang.Double

==== boolean ====
Name: boolean
Type name: boolean
Simple name: boolean
Modifiers: 1041 (public abstract final)
isPrimitive: true
isSynthetic: false
Package: null
Declaring class: null
Wrapper type: class java.lang.Boolean

==== char ====
Name: char
Type name: char
Simple name: char
Modifiers: 1041 (public abstract final)
isPrimitive: true
isSynthetic: false
Package: null
Declaring class: null
Wrapper type: class java.lang.Character

==== byte ====
Name: byte
Type name: byte
Simple name: byte
Modifiers: 1041 (public abstract final)
isPrimitive: true
isSynthetic: false
Package: null
Declaring class: null
Wrapper type: class java.lang.Byte

==== short ====
Name: short
Type name: short
Simple name: short
Modifiers: 1041 (public abstract final)
isPrimitive: true
isSynthetic: false
Package: null
Declaring class: null
Wrapper type: class java.lang.Short

==== long ====
Name: long
Type name: long
Simple name: long
Modifiers: 1041 (public abstract final)
isPrimitive: true
isSynthetic: false
Package: null
Declaring class: null
Wrapper type: class java.lang.Long

==== float ====
Name: float
Type name: float
Simple name: float
Modifiers: 1041 (public abstract final)
isPrimitive: true
isSynthetic: false
Package: null
Declaring class: null
Wrapper type: class java.lang.Float

==== void ====
Name: void
Type name: void
Simple name: void
Modifiers: 1041 (public abstract final)
isPrimitive: true
isSynthetic: false
Package: null
Declaring class: null
Wrapper type: class java.lang.Void

=== Proof of materialization ===
c1 == c2: true
System.identityHashCode(c1) == System.identityHashCode(c2): true
Lookup by c2: Primitive int
o.getClass(): class java.lang.Class
"#,
    );
}

#[test]
fn should_support_trivial_strings() {
    assert_success("samples.javacore.strings.trivial.TrivialStrings", "8\n");
}

#[test]
fn should_support_trivial_strings_cpool() {
    assert_success(
        "samples.javacore.strings.cpool.trivial.TrivialStringsCPool",
        "8\n",
    );
}

#[test]
fn should_support_trivial_switch() {
    assert_success("samples.javacore.switches.trivial.SwitchExample", "1300\n");
}

#[test]
fn should_go_on_where_a_switch_tells_for_each_key() {
    // Where a switch goes on. A switch of keys next to each other (a table) takes each of its
    // keys, the keys next to the table, and the lowest and the highest int, also when the
    // table is at one end of the ints. A switch of keys far from each other (pairs) takes each
    // key and the keys between them, with forty keys written in another order than theirs.
    // Then the switches the compiler makes of strings, of an enum, of chars, of types with
    // guards, with `yield`, falling through, and one in another. The last method has a table
    // of 8,204 places, 32,816 bytes of code, inside a case of a sparse switch and inside a
    // loop: each case of both switches is further away than a number of two bytes tells.
    // Output matches the reference JVM.
    assert_success(
        "samples.javacore.switches.targets.SwitchTargetsExample",
        r#"a table: 30 40 50 60 70 -1 -1 -1 -1 -1 -1
a table around zero: 1 2 3 4 5 6 0 0 0 0
a table up to the highest int: 1 2 3 4 0 0 0 0
a table from the lowest int: 1 2 3 4 0 0 0 0
pairs: 1 2 3 4 5 6 7 8 9 10
between the pairs: 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0
forty keys: 33 found from -100,000 to 130,000, 1065174, and 2 3 4 4 4 0 0 0
falling through: one two three | two three | three | four other | other
strings: 1 2 3 4 5 6 0 0 0
an enum: RED warm, GREEN cool, BLUE cool, BLACK none
chars: 1 1 2 3 4 0 0
types: nothing, a large circle, a circle of 2, a square of 3, another shape, a negative number, the number 6, the text seven, something else
yielding: 2 4 6 100 -4 9 0
one in another: 1 2 3 4 5 6 7 8
far, in the table: 2 2 2 20 200 2000 20000 20000 20000 20000 20000 20000
far, by pairs: 10 14 18 18 18 18
far, each key of the table and ten on each side: 123406322
"#,
    );
}

#[test]
fn should_support_trivial_treemaps() {
    assert_success(
        "samples.javabase.util.treemap.trivial.TrivialTreeMap",
        "1\n",
    );
}

#[test]
fn should_support_trivial_unsafe_things() {
    let big_endian = if is_bigendian() { 1 } else { 0 };
    let short_bytes = get_ne_bytes_as_string(&24583i16.to_ne_bytes());
    let char_bytes = get_ne_bytes_as_string(&('ї' as u16).to_ne_bytes());
    let int_bytes = get_ne_bytes_as_string(&1611079230i32.to_ne_bytes());
    let long_bytes = get_ne_bytes_as_string(&6919532605457772126i64.to_ne_bytes());
    utils::assert_success_with_utf8_output(
        "samples.jdkinternal.unsafe.trivial.UnsafeUsage",
        &format!(
            r#"isBigEndian: {big_endian}
bytes: [0, 0, 0]
examinee.field3 value got by offset is: 30
examinee.field3 updated by offset: 40
examinee.field3 was not updated: 40
examinee.field4 value got by offset is: FIELD4
examinee.field4 updated by offset: FIELD4_UPDATED
examinee.field4 was not updated: FIELD4_UPDATED
examinee.field5 value got by offset is: 42949672980
compareAndSetLong on field examinee.field5: updated=true currentValue=128849018920
compareAndSetLong on field examinee.field5: updated=false currentValue=128849018920
examinee.field5 value got by offset is: 42949672980
compareAndExchangeLong on field examinee.field5: oldValue=42949672980 currentValue=128849018920
compareAndExchangeLong on field examinee.field5: oldValue=128849018920 currentValue=128849018920
examinees[1] got by offset is `two`: true
examinees[1] updated by offset and set to `three`: true
examinees[1] was not updated and remains the same: true
one.field4 updated by offset to: FIELD4_PUT_REFERENCE_VOLATILE
Class<Integer>.name update new value is java.lang.Positron
State restored. Name is now: java.lang.Integer
Examinee.staticField as java.lang.reflect.Field: static java.lang.String samples.jdkinternal.unsafe.trivial.Examinee.staticField
staticFieldBase: class samples.jdkinternal.unsafe.trivial.Examinee
Current static value: staticFieldValue
New value set via putReference(...): staticFieldNewValue
State restored. Static value is now: staticFieldValue
examinee.field3 value got by offset is: 30
putInt on field examinee.field3: currentValue=1337
examinee.field3 value got by offset is: 30
putIntVolatile on field examinee.field3: currentValue=1337
examinee.field5 value got by offset is: 42949672980
putLong on field examinee.field5: currentValue=128849018920
[0, 0, 0, 0, 0, 100, 0, 0, 0, 0, 0]
byte at index 5 is: 100
[0, 0, 0, 0, 0, 10000, 0, 0, 0, 0, 0]
short at index 5 is: 10000
[0, {short_bytes}, 0]
short at index 1 is: 24583
[a, a, a, a, a, b, a, a, a, a, a]
char at index 5 is: b
[0, {char_bytes}, 0]
char at index 1 is: ї
[0, 0, 0, 0, 0, 1000000000, 0, 0, 0, 0, 0]
int at index 5 is: 1000000000
[0, {int_bytes}, 0]
int at index 1 is: 1611079230
[0, 0, 0, 0, 0, 1000000000000, 0, 0, 0, 0, 0]
long at index 5 is: 1000000000000
[0, {long_bytes}, 0]
long at index 1 is: 6919532605457772126
After copyMemory: [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11]
After copySwapMemory: [3, 2, 1, 0, 7, 6, 5, 4, 11, 10, 9, 8]
"#,
        ),
    );
}

#[test]
fn should_return_zero_for_zero_byte_unsafe_allocation() {
    assert_success(
        "samples.jdkinternal.unsafe.zeroallocation.UnsafeZeroAllocation",
        "true\n",
    );
}

#[test]
fn should_read_chars_from_unsafe_raw_memory() {
    assert_success(
        "samples.jdkinternal.unsafe.rawchar.UnsafeRawChar",
        "char 1046\n\
        char 65534\n\
        short -2\n\
        int -1985229329\n\
        byte -128\n\
        char 1046\n\
        char 65534\n\
        short -2\n\
        int -1985229329\n\
        byte -128\n",
    );
}

#[test]
fn should_access_instance_and_static_fields_with_unsafe() {
    assert_success(
        "samples.jdkinternal.unsafe.subwordfields.UnsafeSubwordFields",
        "byte=-7\n\
        short=1234\n\
        char=1071\n\
        int=123456789\n\
        long=-1234567890123\n\
        reference=instance\n\
        after put: 127 -32768 65535 -2147483648 9223372036854775807 put\n\
        static byte=9\n\
        static short=-300\n\
        static char=8364\n\
        static int=-42\n\
        static long=9876543210\n\
        static reference=static\n\
        after static put: -1 32767 65 2147483647 -9223372036854775808 static put\n",
    );
}

#[test]
fn should_set_unsafe_array_memory() {
    // partially filled multi-byte elements depend on the platform's byte order
    utils::assert_same_as_reference_jvm(
        &["--add-exports", "java.base/jdk.internal.misc=ALL-UNNAMED"],
        "samples.jdkinternal.unsafe.setmemory.UnsafeSetMemoryArray",
        Success,
    );
}

#[test]
fn should_copy_unsafe_raw_memory() {
    // copies between multi-byte array elements depend on the platform's byte order
    utils::assert_same_as_reference_jvm(
        &["--add-exports", "java.base/jdk.internal.misc=ALL-UNNAMED"],
        "samples.jdkinternal.unsafe.copyraw.UnsafeCopyRawMemory",
        Success,
    );
}

#[test]
fn should_copy_swap_unsafe_raw_memory() {
    // the swapped elements are read back in the platform's byte order
    utils::assert_same_as_reference_jvm(
        &["--add-exports", "java.base/jdk.internal.misc=ALL-UNNAMED"],
        "samples.jdkinternal.unsafe.copyswapraw.UnsafeCopySwapRawMemory",
        Success,
    );
}

#[test]
fn should_compare_and_exchange_unsafe_raw_memory_atomically() {
    assert_success(
        "samples.jdkinternal.unsafe.rawatomic.UnsafeRawAtomicCas",
        "allocations aligned: true\n\
        int set: true\n\
        int set, stale: false\n\
        int exchange, stale: 20\n\
        int exchange: 20\n\
        ints: 10 30\n\
        long set: true\n\
        long set, stale: false\n\
        long exchange, stale: -9223372036854775808\n\
        long exchange: -9223372036854775808\n\
        long: -1\n\
        getAndAddInt: 10 -> 15\n\
        getAndSetLong: -1 -> 42\n\
        concurrent int: 8000\n\
        concurrent long: 24000\n",
    );
}

#[test]
fn should_execute_var_handle_fences() {
    assert_success(
        "samples.javacore.varhandle.fullfence.VarHandleFullFence",
        "fullFence\n\
        acquireFence\n\
        releaseFence\n\
        loadLoadFence\n\
        storeStoreFence\n",
    );
}

fn get_ne_bytes_as_string(bytes: &[u8]) -> String {
    bytes.iter().map(|b| b.to_string()).join(", ")
}

#[test]
fn should_support_trivial_util_arrays() {
    assert_success(
        "samples.javabase.util.arrays.trivial.TrivialUtilArrays",
        r#"Binary search result: 9
Arrays are equal: false
Arrays compare: 1
Arrays compareUnsigned: -1
Mismatched index: 9
Hash code: 2117675315
List: [1, 2, 3]
String: [10, 20, 30, 40, 50, 60, 70, 80, 90, 100]
Copied: [10, 20, 30, 40, 50]
Copied of range: [60, 70, 80, 90, 100]
Filled: [10, -42, -42, -42, -42, -42, -42, -42, -42, 100]
Sorted: [-42, -42, -42, -42, -42, -42, -42, -42, 10, 100]
Integer[] third: [10, 20, 30, 40, 50, 60, 70, 80, 90, 100]
Sorted Integer[] third in reverse order: [100, 90, 80, 70, 60, 50, 40, 30, 20, 10]
Arrays are deep equals: true
Deep hash code: 32833
Deep string: [[1, 2], [3, 4]]
"#,
    );
}

#[test]
fn should_support_unsafe_object_field_offset() {
    assert_success(
        "samples.jdkinternal.unsafe.objectfieldoffset.UnsafeObjectFieldOffset",
        r#"int is compared and set successfully
Another int is compared and set successfully
Fields are initialized correctly
Fields are compared and set successfully
"#,
    );
}

#[test]
fn should_report_unsafe_object_field_offset_of_static_and_missing_fields() {
    // JDK 25 returns a static field's offset and throws a bare InternalError for a missing one,
    // while JDK 26+ throws InternalErrors naming the field for both
    utils::assert_same_as_reference_jvm(
        &["--add-exports", "java.base/jdk.internal.misc=ALL-UNNAMED"],
        "samples.jdkinternal.unsafe.objectfieldoffseterrors.UnsafeObjectFieldOffsetErrors",
        Success,
    );
}

#[test]
fn should_support_wide_instructions() {
    assert_success(
        "samples.javacore.wide.instructions.trivial.WideInstructionsExample",
        r#"20
16.0
31.0
10001000000
Updated wide test
Testing GOTO_W
"#,
    );
}

#[test]
fn should_give_every_call_its_own_caller() {
    // A method that asks who called it gets the class that made that call, every time: what
    // the VM keeps of a method for the walk of the stack is of the method, and not of who
    // called it last. MethodHandles.lookup() is called by three classes in turn, a hundred and
    // fifty times; by reflection, by two classes in turn; a method that asks is called by reflection
    // and by a handle; from forty frames down; by reflection on reflection up to six times
    // over, where the caller is many frames of the JDK away; and by four threads at once.
    // Output matches the reference JVM.
    assert_success(
        "samples.reflection.callerclass.CallerClassCallsExample",
        r#"three callers in turn, a hundred and fifty calls: 50 50 50, another 0
this class asks: samples.reflection.callerclass.CallerClassCallsExample
the method called by reflection, by two classes in turn: 40 40
a method that asks, called by reflection: First Second
methods that ask, called by handles a hundred times: 100
from forty frames down: First
by reflection on reflection, one to six times over: Second Second Second Second Second Second
four threads, two callers: 400, failed 0
"#,
    );
}

#[test]
fn should_take_the_arguments_of_a_reflective_call_as_the_reference_jvm_does() {
    // The arguments and the result of a call by reflection, before anything of
    // java.lang.invoke is used: then the JDK calls by a native of the VM, which opens the
    // boxes of the arguments and makes the box of the result itself. A box goes for its own
    // primitive type and for each wider one, with the value that the wider type has for it,
    // and for no other. An object goes for its class, for a class above it and for an
    // interface it has, and so does an array. What does not go, a wrong number of arguments
    // and an object that is not of the class of the method are refused in the words of the
    // JDK, before the method runs. A constructor takes its arguments in the same way. A
    // result comes in the box of its type, which for a small value is the box that its class
    // keeps. Output matches the reference JVM.
    assert_success(
        "samples.reflection.arguments.ReflectionArgumentsExample",
        r#"a value of each type: true -2 c -400 500000 6000000000 7.5 8.25 t
Boolean true goes for boolean true
Byte -5 goes for byte -5 short -5 int -5 long -5 float -5.0 double -5.0
Character a goes for char 97 int 97 long 97 float 97.0 double 97.0
Short -300 goes for short -300 int -300 long -300 float -300.0 double -300.0
Integer 16777217 goes for int 16777217 long 16777217 float 1.6777216E7 double 1.6777217E7
Long 9007199254740993 goes for long 9007199254740993 float 9.007199E15 double 9.007199254740992E15
Float 1.25 goes for float 1.25 double 1.25
Double 1.0E300 goes for double 1.0E300
an Integer for a short, a Long for an int, a Double for a float: refused (argument type mismatch) refused (argument type mismatch) refused (argument type mismatch)
a String for an int, an array for a long, nothing for a boolean: refused (argument type mismatch) refused (argument type mismatch) refused
results: Boolean true Byte -128 Character z Short 0 Integer -2147483648 Long 9000000000000000000 Float 2.5 Double 0.3333333333333333
a result of a narrower argument: Long 9 Double 33.0 Float 3.5 Integer -128
no result, a String, no String: null String text null
the box of a small result is the one that its class keeps: true true
for an Object: text 5 null
for a String: text! no text refused (argument type mismatch) refused (argument type mismatch)
for a class: shape square refused (argument type mismatch) no shape
for an interface: shape square refused (argument type mismatch)
for a Number: 7 7 refused (argument type mismatch)
for an array of int: 3 refused (argument type mismatch) refused (argument type mismatch) refused (argument type mismatch)
for an array of objects: 2 2 refused (argument type mismatch) refused (argument type mismatch)
for an array of arrays: 4 refused (argument type mismatch) refused (argument type mismatch)
too few and too many: refused (wrong number of arguments: 0 expected: 1) refused (wrong number of arguments: 2 expected: 1) refused (wrong number of arguments: 1 expected: 0) refused (wrong number of arguments: 0 expected: 1)
none, in an array and in no array: none none
the count comes before the types: refused (wrong number of arguments: 2 expected: 1)
on an object of the class and of a subclass: 13 24 24 18 shape square
on an object of another class: refused (object of type java.lang.String is not an instance of samples.reflection.arguments.ReflectionArgumentsExample$Shape) refused (object of type java.lang.String is not an instance of samples.reflection.arguments.ReflectionArgumentsExample$Named)
on an array: refused (object of type [Lsamples.reflection.arguments.ReflectionArgumentsExample$Shape; is not an instance of samples.reflection.arguments.ReflectionArgumentsExample$Shape)
on no object: java.lang.NullPointerException
on no object, when the method is made accessible: java.lang.NullPointerException
the object comes before the arguments: refused (object of type java.lang.String is not an instance of samples.reflection.arguments.ReflectionArgumentsExample$Shape) refused (object of type java.lang.String is not an instance of samples.reflection.arguments.ReflectionArgumentsExample$Shape)
a static method takes any object: 8 8
a constructor: 6 113 1019 4
with narrower arguments: 101 1 20 584
with arguments that do not go: refused (argument type mismatch) refused (argument type mismatch) refused (argument type mismatch) refused (argument type mismatch) refused (argument type mismatch) refused
with too few and too many: refused (wrong number of arguments: 0 expected: 1) refused (wrong number of arguments: 2 expected: 1) refused (wrong number of arguments: 1 expected: 0) refused (wrong number of arguments: 0 expected: 3)
three hundred rounds: 115980 1.0000140846E11 60
"#,
    );
}

#[rstest]
#[case::as_the_jdk_chooses(&[])]
// Every call by the native of the VM, after the lambda too.
#[case::native_only(&["-Djdk.reflect.useNativeAccessorOnly=true"])]
fn should_initialize_the_class_and_wrap_the_exception_of_a_reflected_method(
    #[case] jvm_options: &[&str],
) {
    // A call by reflection initializes the class that declares the method before anything
    // else, once, also when the call is then refused; what the initializer throws is thrown as
    // it is, and the class stays out of use. What the method or the constructor throws, an
    // error and an exception of the VM too, is the cause of an InvocationTargetException: so
    // an IllegalArgumentException of the method is told from a refused call. The first part
    // runs before anything of java.lang.invoke is used, when the JDK calls by a native of the
    // VM; the second after a lambda, when it calls by method handles. Output matches the
    // reference JVM.
    utils::assert_with_all_args(
        jvm_options,
        "samples.reflection.exceptions.ReflectionExceptionsExample",
        &[],
        r#"before java.lang.invoke is in use
a constructor:   Late is initialized
  Late is made
Late
another of the class:   Late is made of an int
Late
a static method:   Other is initialized
8
the method again: 10
a static method of a superclass, asked of the subclass:   Base is initialized
base
a static method of an interface:   Greeter is initialized
greeting
a call that is refused:   Refused is initialized
java.lang.IllegalArgumentException
a constructor that is refused: java.lang.IllegalArgumentException (wrong number of arguments: 0 expected: 1)
the method of that class: 2
an initializer that throws: java.lang.ExceptionInInitializerError of java.lang.IllegalStateException (broken)
its class after that: java.lang.NoClassDefFoundError of java.lang.ExceptionInInitializerError
a constructor of it: java.lang.NoClassDefFoundError of java.lang.ExceptionInInitializerError
a checked exception: java.lang.reflect.InvocationTargetException of java.lang.Exception (checked)
an unchecked exception: java.lang.reflect.InvocationTargetException of java.lang.IllegalStateException (unchecked)
an error: java.lang.reflect.InvocationTargetException of java.lang.AssertionError (error)
an exception of the VM, from six calls in: java.lang.reflect.InvocationTargetException of java.lang.NegativeArraySizeException
on an object: java.lang.reflect.InvocationTargetException of java.lang.UnsupportedOperationException (on an object)
in a constructor: java.lang.reflect.InvocationTargetException of java.lang.IllegalArgumentException (why)
an exception of the method that looks like a refusal: java.lang.reflect.InvocationTargetException of java.lang.IllegalArgumentException (of the method)
a NullPointerException in the method: java.lang.reflect.InvocationTargetException of java.lang.NullPointerException
a ClassCastException in the method: java.lang.reflect.InvocationTargetException of java.lang.ClassCastException
in a method that calls by reflection itself: java.lang.reflect.InvocationTargetException of java.lang.reflect.InvocationTargetException of java.lang.IllegalStateException (unchecked)
after its finally: java.lang.reflect.InvocationTargetException of java.lang.IllegalStateException (cleaned)
the finally ran: 1
the target is the cause: true
the cause was thrown in: unchecked
the wrapper was thrown under: main
three hundred calls: 30000 100
after a lambda
a constructor:   LateAgain is initialized
  LateAgain is made
LateAgain
a static method:   OtherAgain is initialized
8
the method again: 10
an initializer that throws: java.lang.ExceptionInInitializerError of java.lang.IllegalStateException (broken again)
its class after that: java.lang.NoClassDefFoundError of java.lang.ExceptionInInitializerError
a checked exception: java.lang.reflect.InvocationTargetException of java.lang.Exception (checked)
an error: java.lang.reflect.InvocationTargetException of java.lang.AssertionError (error)
on an object: java.lang.reflect.InvocationTargetException of java.lang.UnsupportedOperationException (on an object)
in a constructor: java.lang.reflect.InvocationTargetException of java.lang.IllegalArgumentException (why)
in a method that calls by reflection itself: java.lang.reflect.InvocationTargetException of java.lang.reflect.InvocationTargetException of java.lang.IllegalStateException (unchecked)
three hundred calls: 30000 100
"#,
        "",
        Success,
        0,
        HashMap::default(),
    );
}

#[test]
fn should_get_caller_class() {
    const ENTRY: &str =
        "samples.jdkinternal.reflection.getcallerclass.ReflectionGetCallerClassExample";
    const EXPECTED: &str = r#"direct: samples.jdkinternal.reflection.getcallerclass.ReflectionGetCallerClassExample
from another class: samples.jdkinternal.reflection.getcallerclass.Caller
from a nested class: samples.jdkinternal.reflection.getcallerclass.ReflectionGetCallerClassExample$Nested
from a lambda: samples.jdkinternal.reflection.getcallerclass.ReflectionGetCallerClassExample
from a deeper frame of the same class: samples.jdkinternal.reflection.getcallerclass.Caller
caller-sensitive method through reflection: samples.jdkinternal.reflection.getcallerclass.ReflectionGetCallerClassExample
its caller through reflection: samples.jdkinternal.reflection.getcallerclass.Caller
caller-sensitive method through a method handle: samples.jdkinternal.reflection.getcallerclass.ReflectionGetCallerClassExample
its caller through a method handle: samples.jdkinternal.reflection.getcallerclass.Caller
called from a method that is not caller-sensitive: java.lang.InternalError: CallerSensitive annotation expected at frame 1
called from an annotated method outside the JDK: java.lang.InternalError: CallerSensitive annotation expected at frame 1
"#;
    assert_eq!(
        utils::run_reference_jvm(
            &[
                "--add-exports",
                "java.base/jdk.internal.reflect=ALL-UNNAMED"
            ],
            ENTRY
        )
        .stdout,
        EXPECTED,
        "the reference JVM disagrees with the expectation"
    );
    assert_success(ENTRY, EXPECTED);
}

#[test]
fn should_initialize_system_on_load() {
    assert_success("samples.system.load.SystemLoad", "4321\n");
}

#[test]
fn should_replace_system_input_stream() {
    assert_success("samples.system.setin.SystemSetInExample", "65\n66\n");
}

#[test]
fn should_operate_with_map_interface() {
    assert_success(
        "samples.javabase.util.mapinterface.usage.AdvancedMapInterfaceUsage",
        r#"java.util.HashMap
Map size is 3
Map contains key 'two'
Removed key 'three' with value '3'
Value for key 'four' is '4'
Sum of lengths of keys and values is 9
Map contains key 'nullKey' with null value
Merged key 'one' with value '10'
Computed key 'two' with value '2'
Replaced null value with 'DEFAULT'
One key starts with 'n'
Map is empty

java.util.TreeMap
Map size is 3
Map contains key 'two'
Removed key 'three' with value '3'
Value for key 'four' is '4'
Sum of lengths of keys and values is 9
Map contains key 'nullKey' with null value
Merged key 'one' with value '10'
Computed key 'two' with value '2'
Replaced null value with 'DEFAULT'
One key starts with 'n'
Map is empty

java.util.LinkedHashMap
Map size is 3
Map contains key 'two'
Removed key 'three' with value '3'
Value for key 'four' is '4'
Sum of lengths of keys and values is 9
Map contains key 'nullKey' with null value
Merged key 'one' with value '10'
Computed key 'two' with value '2'
Replaced null value with 'DEFAULT'
One key starts with 'n'
Map is empty

"#,
    );
}

#[test]
fn should_perform_integral_calculations_with_overflow() {
    assert_success(
        "samples.arithmetics.overflow.ArithmeticIntegralOverflow",
        r#"class java.lang.Byte:
add overflow: -128
mul overflow: -2
div overflow: -128
neg overflow: -128
rem overflow: 0
shl overflow: -2
shr overflow: -64
ushl overflow: -64
sub overflow: 127

class java.lang.Short:
add overflow: -32768
mul overflow: -2
div overflow: -32768
neg overflow: -32768
rem overflow: 0
shl overflow: -2
shr overflow: -16384
ushl overflow: -16384
sub overflow: 32767

class java.lang.Integer:
add overflow: -2147483648
mul overflow: -2
div overflow: -2147483648
neg overflow: -2147483648
rem overflow: 0
shl overflow: -2
shr overflow: -1073741824
ushl overflow: 1073741824
sub overflow: 2147483647

class java.lang.Long:
add overflow: -9223372036854775808
mul overflow: -2
div overflow: -9223372036854775808
neg overflow: -9223372036854775808
rem overflow: 0
shl overflow: -2
shr overflow: -4611686018427387904
ushl overflow: 4611686018427387904
sub overflow: 9223372036854775807

"#,
    );
}

#[test]
fn should_throw_arithmetic_exception_for_integral_division_by_zero() {
    // JVMS §6.5: `idiv`/`ldiv`/`irem`/`lrem` throw for a zero divisor, with HotSpot's message, and
    // the exception unwinds like any other. The only overflowing division wraps and doesn't throw.
    assert_success(
        "samples.arithmetics.divbyzero.IntegralDivisionByZero",
        r#"int /: java.lang.ArithmeticException: / by zero
int %: java.lang.ArithmeticException: / by zero
long /: java.lang.ArithmeticException: / by zero
long %: java.lang.ArithmeticException: / by zero
int / in callee: java.lang.ArithmeticException: / by zero
int / after a caught callee exception = 101
int / after a native call = 101
int MIN_VALUE / -1 = -2147483648
int MIN_VALUE % -1 = 0
long MIN_VALUE / -1 = -9223372036854775808
long MIN_VALUE % -1 = 0
"#,
    );
}

#[test]
fn should_report_uncaught_integral_division_by_zero() {
    // The trace must point at the dividing instruction, so the exception has to be raised before
    // the VM moves past it.
    utils::assert_with_all_args(
        &[],
        "samples.arithmetics.divbyzero.IntegralDivisionByZero",
        &["uncaught"],
        "",
        r#"Exception in thread "main" java.lang.ArithmeticException: / by zero
	at samples.arithmetics.divbyzero.IntegralDivisionByZero.divide(IntegralDivisionByZero.java:43)
	at samples.arithmetics.divbyzero.IntegralDivisionByZero.main(IntegralDivisionByZero.java:15)
"#,
        utils::ExecutionResult::Failure,
        1,
        HashMap::default(),
    );
}

#[test]
fn should_print_to_stdout() {
    assert_success("samples.system.outexample.SystemOutExample", "42\n");
}

#[test]
fn should_return_class_name() {
    assert_success(
        "samples.reflection.trivial.classgetname.ClassGetNameExample",
        r#"java.lang.String
java.lang.Character$UnicodeBlock
byte
[Ljava.lang.Object;
[[[[[[[I
[[[[[[I
"#,
    );
}

#[test]
fn should_support_one_interface_extends_another() {
    assert_success(
        "samples.inheritance.interfaces.oneinterfaceextendsanother.OneInterfaceExtendsAnother",
        "-400\n",
    );
}

#[test]
fn should_use_grandparent_method_via_super() {
    assert_success(
        "samples.inheritance.usegrandparentmethodviasuper.UseGrandParentMethodViaSuperExample",
        "1337\n",
    );
}

#[test]
fn should_write_file_to_fs() {
    let (file_path, _guard) = tmp_file("test.txt");
    assert_file_with_args(
        "samples.io.fileoutputstreamexample.FileOutputStreamExample",
        &[&file_path],
        &file_path,
        "CAFEBABE",
        "",
    )
}

#[test]
fn should_sync_file_descriptor() {
    let (file_path, _guard) = tmp_file("synced.txt");
    utils::assert_success_with_args(
        "samples.io.filedescriptorsync.FileDescriptorSync",
        &[&file_path],
        "completed\n\
        read-only completed\n\
        closed: java.io.SyncFailedException: sync failed\n\
        invalid: java.io.SyncFailedException: sync failed\n",
    );
    assert_eq!(std::fs::read(file_path).unwrap(), b"synced");
}

#[test]
fn should_list_directory_entries() {
    let temp = tempfile::TempDir::new().unwrap();
    let populated = temp.path().join("populated");
    std::fs::create_dir(&populated).unwrap();
    std::fs::write(populated.join("zeta.txt"), b"z").unwrap();
    std::fs::write(populated.join("alpha.txt"), b"a").unwrap();
    std::fs::create_dir(populated.join("nested")).unwrap();
    let empty = temp.path().join("empty");
    std::fs::create_dir(&empty).unwrap();
    let missing = temp.path().join("missing");
    let regular_file = temp.path().join("file.txt");
    std::fs::write(&regular_file, b"f").unwrap();
    // Stored as a compact Latin-1 Java string, which isn't valid UTF-8
    let latin1 = temp.path().join("caf\u{e9}");
    std::fs::create_dir(&latin1).unwrap();
    std::fs::write(latin1.join("entry.txt"), b"e").unwrap();

    utils::assert_success_with_args(
        "samples.io.listdirectory.ListDirectory",
        &[
            populated.to_str().unwrap(),
            empty.to_str().unwrap(),
            missing.to_str().unwrap(),
            regular_file.to_str().unwrap(),
            latin1.to_str().unwrap(),
        ],
        "[alpha.txt, nested, zeta.txt]\n[]\nnull\nnull\n[entry.txt]\n",
    );
}

#[test]
#[cfg(target_os = "linux")] // macOS and Windows file systems reject names that aren't valid Unicode
fn should_list_directory_entries_with_non_utf8_names() {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;

    let temp = tempfile::TempDir::new().unwrap();
    std::fs::write(temp.path().join(OsStr::from_bytes(b"bad-\xff.txt")), b"b").unwrap();
    std::fs::write(temp.path().join("good.txt"), b"g").unwrap();

    utils::assert_success_with_args(
        "samples.io.listdirectory.ListDirectory",
        &[temp.path().to_str().unwrap()],
        "[bad-\\uFFFD.txt, good.txt]\n",
    );
}

#[test]
fn should_read_and_write_single_random_access_file_byte() {
    let (file_path, _guard) = tmp_file("single-byte.bin");
    utils::assert_success_with_args(
        "samples.io.randomaccessfilesinglebyte.RandomAccessFileSingleByte",
        &[&file_path],
        "65\n-1\n",
    );
    assert_eq!(std::fs::read(file_path).unwrap(), b"A");
}

#[test]
fn should_report_random_access_file_pointer() {
    let (file_path, _guard) = tmp_file("pointer.bin");
    utils::assert_success_with_args(
        "samples.io.randomaccessfilepointer.RandomAccessFilePointer",
        &[&file_path],
        "4\n1\n2\n",
    );
}

#[test]
fn should_resize_random_access_file() {
    let (file_path, _guard) = tmp_file("resized.bin");
    utils::assert_success_with_args(
        "samples.io.randomaccessfilesetlength.RandomAccessFileSetLength",
        &[&file_path],
        "4\n6\n",
    );
    assert_eq!(std::fs::read(file_path).unwrap(), b"abcX\0\0");
}

#[test]
fn should_give_the_file_stores() {
    // the file system of a file with its name, type and space, all file systems, and the key of a
    // file, which has the number of its device
    utils::assert_same_as_reference_jvm(
        &[],
        "samples.io.filestores.FileStoresExample",
        ExecutionResult::Success,
    );
}

#[test]
fn should_create_change_and_delete_files() {
    utils::assert_same_as_reference_jvm_in_new_dir(
        "samples.io.fileoperations.FileOperations",
        |dir| {
            // links to delete; Windows needs privileges to make them
            #[cfg(unix)]
            {
                std::os::unix::fs::symlink("nowhere", dir.join("dangling")).unwrap();
                std::os::unix::fs::symlink("a", dir.join("linked")).unwrap();
            }
            #[cfg(windows)]
            let _ = dir;
        },
    );
}

#[test]
fn should_support_file_output_stream_exceptions() {
    let (file_path, tmp_dir) = tmp_file("test.txt");
    let dir_path = tmp_dir.as_ref().display().to_string();

    let msg = if cfg!(windows) {
        "Access is denied. (os error 5)"
    } else {
        "Is a directory (os error 21)"
    };
    let expected_stdout = format!(
        r#"openFile: java.io.FileNotFoundException: {dir_path} ({msg})
writeByte: java.io.IOException: Stream Closed
writeBytes: java.io.IOException: Stream Closed
"#
    );
    // the path of the temporary directory may be outside ASCII
    utils::assert_with_all_args(
        &utils::UTF8_OUTPUT,
        "samples.io.fileoutputstreamthrowexample.FileOutputStreamThrowExample",
        &[&file_path],
        &expected_stdout,
        "",
        Success,
        0,
        HashMap::default(),
    );
    assert_eq!(std::fs::read_to_string(&file_path).unwrap(), "A");
}

#[test]
fn should_write_file_to_fs_with_buffered_stream() {
    let (file_path, _guard) = tmp_file("buffered_output.txt");
    assert_file_with_args(
        "samples.io.bufferedoutputstreamchunkingexample.BufferedOutputStreamChunkingExample",
        &[&file_path],
        &file_path,
        "This is a test for BufferedOutputStream chunking.",
        "",
    )
}

#[test]
fn should_write_file_with_print_stream() {
    let (file_path, _guard) = tmp_file("print_stream_test.txt");
    let expected_file_content = r#"Hello, PrintStream!
First Line
Second Line
Third Line
Hello Alice, you are 30 years old.
This will go to the file instead of the console.
Hello as raw bytes
Person{name='John', age=25}
This is written immediately. This follows after flush.
This is an example of chaining PrintStreams.
"#;
    assert_file_with_args(
        "samples.io.printstreamexample.PrintStreamExample",
        &[&file_path],
        &file_path,
        expected_file_content,
        "",
    );
}

#[test]
fn should_write_read_instance_fields() {
    assert_success(
        "samples.fields.instance.ints.InstanceFieldsUserInts",
        "110022\n",
    );
}

#[test]
fn should_write_read_instance_fields_with_longs() {
    assert_success(
        "samples.fields.instance.longs.InstanceFieldsUserLong",
        "4380866642760\n",
    );
}

#[test]
fn should_write_read_static_fields() {
    assert_success(
        "samples.fields.staticinitialization.ints.StaticFieldsUserInts",
        "110022\n",
    );
}

#[test]
fn should_resolve_jni_static_fields_by_declaring_class_and_signature() {
    let lib_dir_path = format!("-Djava.library.path={}", env!("JNI_TEST_LIB_PATH"));
    utils::assert_with_all_args(
        &[&lib_dir_path],
        "samples.jni.staticfields.JniStaticFieldResolution",
        &[],
        // matches the reference JVM
        "int value of the parent: 17\n\
        long value of the child: 9000000000\n\
        static field behind an instance field: 1\n\
        field of an uninitialized superinterface: 0\n\
        field of an uninitialized interface: 0\n\
        initialize the interfaces: 8 shared\n\
        field of a superinterface: 7\n\
        field of an interface: 8\n\
        object field of a superinterface: shared\n\
        missing field: java.lang.NoSuchFieldError: missing\n\
        wrong type: java.lang.NoSuchFieldError: CONSTANT\n\
        malformed signature: java.lang.NoSuchFieldError: value\n\
        set the parent's field: 42 9000000000\n\
        set a missing field: java.lang.NoSuchFieldError: missing\n",
        r#"WARNING: A restricted method in java.lang.System has been called
WARNING: java.lang.System::loadLibrary has been called by samples.jni.staticfields.JniStaticFieldResolution in an unnamed module
WARNING: Use --enable-native-access=ALL-UNNAMED to avoid a warning for callers in this module
WARNING: Restricted methods will be blocked in a future release unless native access is enabled

"#,
        utils::ExecutionResult::Success,
        0,
        HashMap::default(),
    );
}

#[test]
fn should_make_a_method_handle_constant_of_every_kind() {
    // Hand-made bytecode (see `utils/classfile_generators`): method handle constants of the
    // kinds that the javac of today never puts in a class file, each loaded by `ldc` and
    // called: `putStatic` and `getStatic`, `putField` and `getField`, and `invokeSpecial` of a
    // private method. The last one is the method of a lambda as well, which is how a javac
    // before Java 9 made `this::add`. Then: a constant is one handle however often it is
    // loaded, and the types of two of the handles. Output matches the reference JVM verbatim.
    assert_success(
        "samples.methodhandles.constants.MethodHandleConstantsGeneratedExample",
        "9\n\
         11\n\
         42\n\
         111\n\
         true\n\
         (MethodHandleConstantsGeneratedExample)int\n\
         (MethodHandleConstantsGeneratedExample,int)int\n",
    );
}

#[test]
fn should_make_handles_of_a_reflected_field() {
    // `Lookup.unreflectGetter`, `unreflectSetter` and `unreflectVarHandle`: a method handle or a
    // var handle that is made of a `java.lang.reflect.Field`. A getter and a setter of a field
    // of an object, of a static field, of a private field that holds a reference and of a
    // field of another class; what such a handle tells of itself; a setter of a final field,
    // which is refused; and a var handle of a field. The output is that of the reference JVM.
    assert_success(
        "samples.methodhandles.unreflect.UnreflectedFieldsExample",
        "of an object: 42 42 (UnreflectedFieldsExample)long (UnreflectedFieldsExample,long)void\n\
        static: 15 15 ()int (int)void\n\
        private: first second (UnreflectedFieldsExample)Object\n\
        of another class: 30\n\
        info: getField UnreflectedFieldsExample.amount ()long\n\
        info: putField UnreflectedFieldsExample.amount (long)void\n\
        info: getStatic UnreflectedFieldsExample.counter ()int\n\
        info: putStatic UnreflectedFieldsExample.counter (int)void\n\
        final: fixed\n\
        no setter: java.lang.IllegalAccessException\n\
        no setter: java.lang.IllegalAccessException\n\
        var handle: 42 50 long [class samples.methodhandles.unreflect.UnreflectedFieldsExample]\n\
        static var handle: 100 100\n",
    );
}

#[test]
fn should_walk_the_stack_with_a_stack_walker() {
    // `java.lang.StackWalker`: the class of the caller of a method, from a class, an object,
    // another class and a lambda; the frames of a chain of calls with their classes, methods,
    // descriptors and lines; a stack of a hundred frames, which is more than a batch of the
    // walk has; a walk that takes two frames, and one that skips the first; a frame as an
    // element of a stack trace; a walk that has only the classes of the frames; and a walk
    // inside the function of another walk. The output is that of the reference JVM.
    assert_success(
        "samples.stackwalker.StackWalkerExample",
        "caller: samples.stackwalker.StackWalkerExample\n\
        caller of an object: samples.stackwalker.StackWalkerExample\n\
        caller in another class: samples.stackwalker.StackWalkerExample$Other\n\
        caller in a lambda: samples.stackwalker.StackWalkerExample\n\
        frames: [StackWalkerExample.third(I)Ljava/util/List;:62, StackWalkerExample.second()Ljava/util/List;:57, StackWalkerExample.first()Ljava/util/List;:53, StackWalkerExample.main([Ljava/lang/String;)V:43]\n\
        deep: 101 frames of the recursion, the oldest frame is main\n\
        a few: [aFew, main] main\n\
        element: samples.stackwalker.StackWalkerExample.element(StackWalkerExample.java:100) | samples.stackwalker.StackWalkerExample element StackWalkerExample.java 100 false\n\
        classes only: [StackWalkerExample with no method, StackWalkerExample with no method]\n\
        inside a walk: insideAWalk/true main/true\n\
        no walker frames: true\n",
    );
}

#[test]
fn should_throw_unsatisfied_link_error_for_a_native_method_with_no_function() {
    // A native method that no library has a function for. A call of it throws an
    // UnsatisfiedLinkError that tells the method as the source has it, with the native method
    // on top of its stack trace. The program catches it and goes on, and a second call of the
    // same method throws again.
    assert_success(
        "samples.jni.nofunction.NativeMethodWithNoFunctionExample",
        "java.lang.UnsatisfiedLinkError: 'int samples.jni.nofunction.NativeMethodWithNoFunctionExample.count(long, java.lang.String[])' | count, native: true, frames: 2\n\
        java.lang.UnsatisfiedLinkError: 'int samples.jni.nofunction.NativeMethodWithNoFunctionExample.count(long, java.lang.String[])' | count, native: true, frames: 2\n\
        java.lang.UnsatisfiedLinkError: 'void samples.jni.nofunction.NativeMethodWithNoFunctionExample.touch()' | touch, native: true, frames: 2\n\
        java.lang.UnsatisfiedLinkError: 'double[][] samples.jni.nofunction.NativeMethodWithNoFunctionExample.table(char, java.lang.Object, byte[], boolean)' | table, native: true, frames: 2\n\
        done\n",
    );
}

#[test]
fn should_register_jni_native_method_pointers() {
    let lib_dir_path = format!("-Djava.library.path={}", env!("JNI_TEST_LIB_PATH"));
    utils::assert_with_all_args(
        &[&lib_dir_path],
        "samples.jni.registernatives.RegisterNativesDemo",
        &[],
        // the same as the reference JVM prints
        "register: 0\n\
        call: 42\n\
        register another function: 0\n\
        call: -4\n\
        call the JNI symbol: 42\n\
        register over the JNI symbol: 0\n\
        call: 13\n\
        register no function: 0\n\
        call: java.lang.UnsatisfiedLinkError\n\
        register over the JNI symbol: 0\n\
        unregister: 0\n\
        call: 42\n\
        register a missing method: java.lang.NoSuchMethodError: Method 'int samples.jni.registernatives.RegisterNativesDemo.toString()' name or signature does not match\n\
        register a wrong signature: java.lang.NoSuchMethodError: Method 'int samples.jni.registernatives.RegisterNativesDemo.registered(int)' name or signature does not match\n\
        register a malformed signature: java.lang.NoSuchMethodError: Method ' samples.jni.registernatives.RegisterNativesDemo.registered(int, int)' name or signature does not match\n\
        register a method that isn't native: java.lang.NoSuchMethodError: Method 'int samples.jni.registernatives.RegisterNativesDemo.notNative(int, int)' is not declared as native\n\
        register a batch with a missing method: java.lang.NoSuchMethodError: Method 'int samples.jni.registernatives.RegisterNativesDemo.toString()' name or signature does not match\n\
        call the method before it: 42\n\
        register a negative count: 0\n\
        register a count of 0: 0\n\
        call the JNI symbol of the superclass: 1\n\
        register through the subclass: 0\n\
        call: 100\n\
        unregister the subclass: 0\n\
        call: 100\n\
        unregister the superclass: 0\n\
        call: 1\n",
        r#"WARNING: A restricted method in java.lang.System has been called
WARNING: java.lang.System::loadLibrary has been called by samples.jni.registernatives.RegisterNativesDemo in an unnamed module
WARNING: Use --enable-native-access=ALL-UNNAMED to avoid a warning for callers in this module
WARNING: Restricted methods will be blocked in a future release unless native access is enabled

"#,
        utils::ExecutionResult::Success,
        0,
        HashMap::default(),
    );
}

#[test]
fn should_work_with_arrays_of_long_with_unsafe() {
    assert_success(
        "samples.jdkinternal.unsafe.getlongunaligned.UnsafeGetLongUnalignedExample",
        if is_bigendian() {
            // getting long unaligned is not endianness agnostic
            "2892188478761536005\n2530487614571152720\n2168786750380789835\n1807085886195649350\n1445385023347443265\n1083684502754443580\n722071599494282295\n382888733440751410\n5785795392284602925\n"
        } else {
            "2892188478761536005\n3253889342951919370\n3615590207142302735\n3977291071332686100\n4338991935523069465\n4700692799713452830\n5062393663903836195\n5424094528094219560\n5785795392284602925\n"
        },
    );
}

#[test]
fn should_initialize_arrays_with_default_values() {
    assert_success(
        "samples.arrays.defaultvalues.ArrayDefaultValues",
        r#"Default value in int array: 0
Default value in long array: 0
Default value in byte array: 0
Default value in short array: 0
Default value in float array: 0.0
Default value in double array: 0.0
Default value in char array: 0
Default value in boolean array: false
Default value in String array: null
Default value in 2D int array: 0
Default value in 2D float array: 0.0
"#,
    );
}

#[test]
fn should_support_returning_interface_from_static_method() {
    assert_success(
        "samples.inheritance.staticmethodreturnsinterface.StaticMethodReturnsInterface",
        "[some string]\n",
    );
}

#[test]
fn should_cast_arrays_when_possible() {
    assert_success(
        "samples.javacore.cast.arrays.ArrayCastExample",
        r#"[Ljava.lang.String;
[I
HelloWorld!
"#,
    );
}

#[test]
fn should_support_getting_supper_class() {
    assert_success(
        "samples.reflection.trivial.classgetsuperclassexample.GetSuperclassExample",
        r#"Superclass of java.lang.String: class java.lang.Object
Superclass of java.lang.Integer: class java.lang.Number
Superclass of java.lang.Object: null
Superclass of java.lang.Runnable: null
Superclass of samples.reflection.trivial.classgetsuperclassexample.GetSuperclassExample$ExtendedRunnable: null
Superclass of int: null
Superclass of void: null
Superclass of [Ljava.lang.String;: class java.lang.Object
Superclass of [I: class java.lang.Object
Superclass of [Ljava.lang.Runnable;: class java.lang.Object
Superclass of samples.reflection.trivial.classgetsuperclassexample.GetSuperclassExample$1: class java.lang.Object
Superclass of samples.reflection.trivial.classgetsuperclassexample.GetSuperclassExample$1LocalClass: class java.lang.Object
Superclass of samples.reflection.trivial.classgetsuperclassexample.GetSuperclassExample$InnerClass: class java.lang.Object
Superclass of java.util.concurrent.TimeUnit: class java.lang.Enum
Superclass of java.util.HashMap: class java.util.AbstractMap
"#,
    );
}

#[test]
fn should_check_if_class_is_enum() {
    assert_success(
        "samples.reflection.trivial.isenumexample.IsEnumExample",
        r#"Is TimeUnit enum: true
Is TimeUnit enum: true
Is String enum: false
Is TimeUnit enum: true
Is TimeUnit[] enum: false
Is Runnable enum: false
Is int enum: false
Is void enum: false
"#,
    );
}

#[test]
fn should_check_if_class_is_annotation() {
    assert_success(
        "samples.reflection.trivial.isannotationexample.IsAnnotationExample",
        r#"@MyAnnotation is annotation: true
String.class is annotation: false
@InheritedAnnotation is annotation: true
@MyAnnotation subclass is annotation: true
@SourceAnnotation is annotation: true
Annotation array is annotation: false
int.class is annotation: false
"#,
    );
}

#[test]
fn should_get_class_interfaces() {
    assert_success(
        "samples.reflection.trivial.getinterfacesexample.GetInterfacesExample",
        r#"Interfaces implemented by java.util.Map:
Interfaces implemented by samples.reflection.trivial.getinterfacesexample.GetInterfacesExample$ChildInterface:
	java.util.Map
	java.lang.Runnable
Interfaces implemented by java.util.HashMap:
	java.util.Map
	java.lang.Cloneable
	java.io.Serializable
Interfaces implemented by [Ljava.lang.String;:
	java.lang.Cloneable
	java.io.Serializable
Interfaces implemented by int:
"#,
    );
}

#[test]
fn should_return_declaring_class() {
    assert_success(
        "samples.reflection.trivial.classgetdeclaringclassexample.GetDeclaringClassExample",
        r#"double: null
[Ljava.lang.String;: null
samples.reflection.trivial.classgetdeclaringclassexample.GetDeclaringClassExample: null
samples.reflection.trivial.classgetdeclaringclassexample.GetDeclaringClassExample$TopLevel: class samples.reflection.trivial.classgetdeclaringclassexample.GetDeclaringClassExample
samples.reflection.trivial.classgetdeclaringclassexample.GetDeclaringClassExample$SimpleNested$Inner: class samples.reflection.trivial.classgetdeclaringclassexample.GetDeclaringClassExample$SimpleNested
samples.reflection.trivial.classgetdeclaringclassexample.GetDeclaringClassExample$SimpleNested$StaticNested: class samples.reflection.trivial.classgetdeclaringclassexample.GetDeclaringClassExample$SimpleNested
samples.reflection.trivial.classgetdeclaringclassexample.GetDeclaringClassExample$1: null
samples.reflection.trivial.classgetdeclaringclassexample.GetDeclaringClassExample$1LocalClass: null
samples.reflection.trivial.classgetdeclaringclassexample.GetDeclaringClassExample$1StaticMethodInner: null
samples.reflection.trivial.classgetdeclaringclassexample.GetDeclaringClassExample$DeepNesting$Inner: class samples.reflection.trivial.classgetdeclaringclassexample.GetDeclaringClassExample$DeepNesting
samples.reflection.trivial.classgetdeclaringclassexample.GetDeclaringClassExample$DeepNesting$Inner$DeepInner: class samples.reflection.trivial.classgetdeclaringclassexample.GetDeclaringClassExample$DeepNesting$Inner
samples.reflection.trivial.classgetdeclaringclassexample.GetDeclaringClassExample$DeepNesting$Inner$DeepInner: class samples.reflection.trivial.classgetdeclaringclassexample.GetDeclaringClassExample$DeepNesting$Inner
samples.reflection.trivial.classgetdeclaringclassexample.GetDeclaringClassExample$$Lambda/0x0000: null
"#,
    );
}

#[test]
fn should_operate_with_var_args() {
    assert_success(
        "samples.javacore.varargs.trivial.VarArgsExample",
        r#"4
1000000000000
3.14
[1337]
{42=1}
"#,
    );
}

#[test]
fn should_support_getting_declared_methods() {
    assert_success(
        "samples.reflection.trivial.declaredmethods.DeclaredMethodsExample",
        r#"Class: samples.reflection.trivial.declaredmethods.DeclaredMethodsExample
All declared methods:
Information about method:sampleMethod
------------------------------------------------
String representation:private native java.lang.String[] samples.reflection.trivial.declaredmethods.DeclaredMethodsExample.sampleMethod(java.lang.String,int,double[]) throws java.io.IOError,java.lang.NullPointerException
Generic String representation: private native java.lang.String[] samples.reflection.trivial.declaredmethods.DeclaredMethodsExample.sampleMethod(java.lang.String,int,double...) throws java.io.IOError,java.lang.NullPointerException
Class:class samples.reflection.trivial.declaredmethods.DeclaredMethodsExample
Return Type:class [Ljava.lang.String;
Modifiers:private transient native
Parameter Count:3
Parameter Types:
 - java.lang.String
 - int
 - [D
Generic Parameter Types:
 - java.lang.String
 - int
 - double[]
Is Synthetic:false
Is Default:false
Is Bridge:false
Exception Types:
 - java.io.IOError
 - java.lang.NullPointerException
Generic Exception Types:
 - java.io.IOError
 - java.lang.NullPointerException
Is VarArgs:true
Generic Return Type:class [Ljava.lang.String;

Information about method:lambda$print$0
------------------------------------------------
String representation:private static int samples.reflection.trivial.declaredmethods.DeclaredMethodsExample.lambda$print$0(java.lang.reflect.Method,java.lang.reflect.Method)
Generic String representation: private static int samples.reflection.trivial.declaredmethods.DeclaredMethodsExample.lambda$print$0(java.lang.reflect.Method,java.lang.reflect.Method)
Class:class samples.reflection.trivial.declaredmethods.DeclaredMethodsExample
Return Type:int
Modifiers:private static
Parameter Count:2
Parameter Types:
 - java.lang.reflect.Method
 - java.lang.reflect.Method
Generic Parameter Types:
 - java.lang.reflect.Method
 - java.lang.reflect.Method
Is Synthetic:true
Is Default:false
Is Bridge:false
Exception Types:
Generic Exception Types:
Is VarArgs:false
Generic Return Type:int

Information about method:print
------------------------------------------------
String representation:private static void samples.reflection.trivial.declaredmethods.DeclaredMethodsExample.print(java.lang.reflect.Method)
Generic String representation: private static void samples.reflection.trivial.declaredmethods.DeclaredMethodsExample.print(java.lang.reflect.Method)
Class:class samples.reflection.trivial.declaredmethods.DeclaredMethodsExample
Return Type:void
Modifiers:private static
Parameter Count:1
Parameter Types:
 - java.lang.reflect.Method
Generic Parameter Types:
 - java.lang.reflect.Method
Is Synthetic:false
Is Default:false
Is Bridge:false
Exception Types:
Generic Exception Types:
Is VarArgs:false
Generic Return Type:void

Information about method:print
------------------------------------------------
String representation:private static void samples.reflection.trivial.declaredmethods.DeclaredMethodsExample.print(java.lang.reflect.Method[])
Generic String representation: private static void samples.reflection.trivial.declaredmethods.DeclaredMethodsExample.print(java.lang.reflect.Method[])
Class:class samples.reflection.trivial.declaredmethods.DeclaredMethodsExample
Return Type:void
Modifiers:private static
Parameter Count:1
Parameter Types:
 - [Ljava.lang.reflect.Method;
Generic Parameter Types:
 - java.lang.reflect.Method[]
Is Synthetic:false
Is Default:false
Is Bridge:false
Exception Types:
Generic Exception Types:
Is VarArgs:false
Generic Return Type:void

Information about method:main
------------------------------------------------
String representation:public static void samples.reflection.trivial.declaredmethods.DeclaredMethodsExample.main(java.lang.String[])
Generic String representation: public static void samples.reflection.trivial.declaredmethods.DeclaredMethodsExample.main(java.lang.String[])
Class:class samples.reflection.trivial.declaredmethods.DeclaredMethodsExample
Return Type:void
Modifiers:public static
Parameter Count:1
Parameter Types:
 - [Ljava.lang.String;
Generic Parameter Types:
 - java.lang.String[]
Is Synthetic:false
Is Default:false
Is Bridge:false
Exception Types:
Generic Exception Types:
Is VarArgs:false
Generic Return Type:void


Public only methods:
Information about method:equals
------------------------------------------------
String representation:public boolean java.lang.Object.equals(java.lang.Object)
Generic String representation: public boolean java.lang.Object.equals(java.lang.Object)
Class:class java.lang.Object
Return Type:boolean
Modifiers:public
Parameter Count:1
Parameter Types:
 - java.lang.Object
Generic Parameter Types:
 - java.lang.Object
Is Synthetic:false
Is Default:false
Is Bridge:false
Exception Types:
Generic Exception Types:
Is VarArgs:false
Generic Return Type:boolean

Information about method:getClass
------------------------------------------------
String representation:public final native java.lang.Class java.lang.Object.getClass()
Generic String representation: public final native java.lang.Class<?> java.lang.Object.getClass()
Class:class java.lang.Object
Return Type:class java.lang.Class
Modifiers:public final native
Parameter Count:0
Parameter Types:
Generic Parameter Types:
Is Synthetic:false
Is Default:false
Is Bridge:false
Exception Types:
Generic Exception Types:
Is VarArgs:false
Generic Return Type:java.lang.Class<?>

Information about method:notify
------------------------------------------------
String representation:public final native void java.lang.Object.notify()
Generic String representation: public final native void java.lang.Object.notify()
Class:class java.lang.Object
Return Type:void
Modifiers:public final native
Parameter Count:0
Parameter Types:
Generic Parameter Types:
Is Synthetic:false
Is Default:false
Is Bridge:false
Exception Types:
Generic Exception Types:
Is VarArgs:false
Generic Return Type:void

Information about method:notifyAll
------------------------------------------------
String representation:public final native void java.lang.Object.notifyAll()
Generic String representation: public final native void java.lang.Object.notifyAll()
Class:class java.lang.Object
Return Type:void
Modifiers:public final native
Parameter Count:0
Parameter Types:
Generic Parameter Types:
Is Synthetic:false
Is Default:false
Is Bridge:false
Exception Types:
Generic Exception Types:
Is VarArgs:false
Generic Return Type:void

Information about method:wait
------------------------------------------------
String representation:public final void java.lang.Object.wait() throws java.lang.InterruptedException
Generic String representation: public final void java.lang.Object.wait() throws java.lang.InterruptedException
Class:class java.lang.Object
Return Type:void
Modifiers:public final
Parameter Count:0
Parameter Types:
Generic Parameter Types:
Is Synthetic:false
Is Default:false
Is Bridge:false
Exception Types:
 - java.lang.InterruptedException
Generic Exception Types:
 - java.lang.InterruptedException
Is VarArgs:false
Generic Return Type:void

Information about method:wait
------------------------------------------------
String representation:public final void java.lang.Object.wait(long) throws java.lang.InterruptedException
Generic String representation: public final void java.lang.Object.wait(long) throws java.lang.InterruptedException
Class:class java.lang.Object
Return Type:void
Modifiers:public final
Parameter Count:1
Parameter Types:
 - long
Generic Parameter Types:
 - long
Is Synthetic:false
Is Default:false
Is Bridge:false
Exception Types:
 - java.lang.InterruptedException
Generic Exception Types:
 - java.lang.InterruptedException
Is VarArgs:false
Generic Return Type:void

Information about method:wait
------------------------------------------------
String representation:public final void java.lang.Object.wait(long,int) throws java.lang.InterruptedException
Generic String representation: public final void java.lang.Object.wait(long,int) throws java.lang.InterruptedException
Class:class java.lang.Object
Return Type:void
Modifiers:public final
Parameter Count:2
Parameter Types:
 - long
 - int
Generic Parameter Types:
 - long
 - int
Is Synthetic:false
Is Default:false
Is Bridge:false
Exception Types:
 - java.lang.InterruptedException
Generic Exception Types:
 - java.lang.InterruptedException
Is VarArgs:false
Generic Return Type:void

Information about method:toString
------------------------------------------------
String representation:public java.lang.String java.lang.Object.toString()
Generic String representation: public java.lang.String java.lang.Object.toString()
Class:class java.lang.Object
Return Type:class java.lang.String
Modifiers:public
Parameter Count:0
Parameter Types:
Generic Parameter Types:
Is Synthetic:false
Is Default:false
Is Bridge:false
Exception Types:
Generic Exception Types:
Is VarArgs:false
Generic Return Type:class java.lang.String

Information about method:hashCode
------------------------------------------------
String representation:public native int java.lang.Object.hashCode()
Generic String representation: public native int java.lang.Object.hashCode()
Class:class java.lang.Object
Return Type:int
Modifiers:public native
Parameter Count:0
Parameter Types:
Generic Parameter Types:
Is Synthetic:false
Is Default:false
Is Bridge:false
Exception Types:
Generic Exception Types:
Is VarArgs:false
Generic Return Type:int

Information about method:main
------------------------------------------------
String representation:public static void samples.reflection.trivial.declaredmethods.DeclaredMethodsExample.main(java.lang.String[])
Generic String representation: public static void samples.reflection.trivial.declaredmethods.DeclaredMethodsExample.main(java.lang.String[])
Class:class samples.reflection.trivial.declaredmethods.DeclaredMethodsExample
Return Type:void
Modifiers:public static
Parameter Count:1
Parameter Types:
 - [Ljava.lang.String;
Generic Parameter Types:
 - java.lang.String[]
Is Synthetic:false
Is Default:false
Is Bridge:false
Exception Types:
Generic Exception Types:
Is VarArgs:false
Generic Return Type:void

"#,
    );
}

#[test]
fn should_support_getting_declared_constructors() {
    assert_success(
        "samples.reflection.trivial.declaredconstructors.DeclaredConstructorsExample",
        r#"Basic Example Constructors:
--------------------------------
Constructor: public samples.reflection.trivial.declaredconstructors.BasicExample()
  Parameter types: []
  Modifier: public
  Throws: []
  Declaring class: class samples.reflection.trivial.declaredconstructors.BasicExample
  Name: samples.reflection.trivial.declaredconstructors.BasicExample
  Parameter count: 0
--------------------------------
Constructor: protected samples.reflection.trivial.declaredconstructors.BasicExample(int)
  Parameter types: [int]
  Modifier: protected
  Throws: []
  Declaring class: class samples.reflection.trivial.declaredconstructors.BasicExample
 - int
  Name: samples.reflection.trivial.declaredconstructors.BasicExample
  Parameter count: 1
--------------------------------
Constructor: private samples.reflection.trivial.declaredconstructors.BasicExample(java.lang.String)
  Parameter types: [class java.lang.String]
  Modifier: private
  Throws: []
  Declaring class: class samples.reflection.trivial.declaredconstructors.BasicExample
 - class java.lang.String
  Name: samples.reflection.trivial.declaredconstructors.BasicExample
  Parameter count: 1
Edge Case Example Constructors:
--------------------------------
Constructor: samples.reflection.trivial.declaredconstructors.EdgeCaseExample()
  Parameter types: []
  Modifier: 
  Throws: []
  Declaring class: class samples.reflection.trivial.declaredconstructors.EdgeCaseExample
  Name: samples.reflection.trivial.declaredconstructors.EdgeCaseExample
  Parameter count: 0
--------------------------------
Constructor: public samples.reflection.trivial.declaredconstructors.EdgeCaseExample(java.lang.String) throws java.lang.IllegalArgumentException
  Parameter types: [class java.lang.String]
  Modifier: public
  Throws: [class java.lang.IllegalArgumentException]
  Declaring class: class samples.reflection.trivial.declaredconstructors.EdgeCaseExample
 - class java.lang.String
 - class java.lang.IllegalArgumentException
  Name: samples.reflection.trivial.declaredconstructors.EdgeCaseExample
  Parameter count: 1
Handle Constructor Exceptions:
No such constructor found: samples.reflection.trivial.declaredconstructors.EdgeCaseExample.<init>(java.lang.Float)
Access Private Constructor:
Constructor: private samples.reflection.trivial.declaredconstructors.BasicExample(java.lang.String)
  Parameter types: [class java.lang.String]
  Modifier: private
  Throws: []
  Declaring class: class samples.reflection.trivial.declaredconstructors.BasicExample
 - class java.lang.String
  Name: samples.reflection.trivial.declaredconstructors.BasicExample
  Parameter count: 1
Private instance created: BasicExample{}
Anonymous Class Constructors:
--------------------------------
Constructor: samples.reflection.trivial.declaredconstructors.DeclaredConstructorsExample$1()
  Parameter types: []
  Modifier: 
  Throws: []
  Declaring class: class samples.reflection.trivial.declaredconstructors.DeclaredConstructorsExample$1
  Name: samples.reflection.trivial.declaredconstructors.DeclaredConstructorsExample$1
  Parameter count: 0
"#,
    );
}

#[test]
fn should_support_class_get_enclosing_method() {
    assert_success(
        "samples.reflection.trivial.enclosingmethod.EnclosingMethodExample",
        r#"Top-level class enclosing method: null
StaticNestedClass enclosing method: null
NonStaticInnerClass enclosing method: null
LocalClass enclosing method: testEnclosingMethods
AnonymousClass enclosing method: testEnclosingMethods
Inside anonymous constructor initializer.
AnonymousClass in constructor enclosing method: testEnclosingMethods
LocalClass in constructor enclosing method: testEnclosingMethods
AnonymousClass in static method enclosing method: getAnonymous
AnonymousClass in static block enclosing method: null
AnonymousClass in static block enclosing class: samples.reflection.trivial.enclosingmethod.EnclosingMethodExample$AnonymousStaticBlock
AnonymousClass in field initializer enclosing method: null
AnonymousClass in field initializer enclosing class: samples.reflection.trivial.enclosingmethod.EnclosingMethodExample$AnonymousStaticBlock
"#,
    );
}

#[test]
fn should_return_system_properties() {
    // paths of the host, such as user.dir and java.home, may be outside ASCII
    let output = get_output_with_raw_args(
        &[
            &utils::UTF8_OUTPUT[..],
            &["samples.system.getpropertyexample.SystemGetPropertyExample"],
        ]
        .concat(),
    );
    let json: Value = serde_json::from_str(&output).expect("Output is not valid JSON");

    // Check exact values
    assert_eq!(json["line.separator"], line_ending());
    assert_eq!(
        json["sun.cpu.endian"],
        if is_bigendian() { "big" } else { "little" }
    );

    // Check os.version format
    let os_version = json["os.version"]
        .as_str()
        .expect("os.version is not a string");
    // on Linux the release of the kernel goes on: `6.8.0-45-generic`
    let re = Regex::new(r"^\d+\.\d+").unwrap();
    assert!(re.is_match(os_version), "os.version format is incorrect");

    let user_dir = json["user.dir"].as_str().expect("user.dir is not a string");
    assert!(user_dir.ends_with("java_classes_for_tests"));

    let os_name = json["os.name"].as_str().expect("os.name is not a string");
    let os_name = os_name.to_lowercase();
    assert!(
        os_name.contains(get_os_name()),
        "os.name format is incorrect"
    );

    let file_separator = json["file.separator"]
        .as_str()
        .expect("file.separator is not a string");
    assert_eq!(file_separator, get_file_separator());

    let path_separator = json["path.separator"]
        .as_str()
        .expect("path.separator is not a string");
    assert_eq!(path_separator, get_path_separator());

    let other_property = json["other.property"]
        .as_str()
        .expect("other.property is not a string");
    assert_eq!(other_property, "null");

    let java_home = json["java.home"]
        .as_str()
        .expect("java.home is not a string");
    assert_eq!(
        java_home,
        env::var("JAVA_HOME").expect("JAVA_HOME is not set")
    );

    let sun_boot_library_path = json["sun.boot.library.path"]
        .as_str()
        .expect("sun.boot.library.path is not a string");

    let expected_sun_boot_library_path = if cfg!(windows) {
        format!(
            "{}\\bin",
            env::var("JAVA_HOME").expect("JAVA_HOME is not set")
        )
    } else {
        format!(
            "{}/lib",
            env::var("JAVA_HOME").expect("JAVA_HOME is not set")
        )
    };
    assert_eq!(sun_boot_library_path, expected_sun_boot_library_path);

    let tmp_dir = json["java.io.tmpdir"]
        .as_str()
        .expect("java.io.tmpdir is not a string");
    assert_eq!(
        tmp_dir,
        env::temp_dir().to_str().expect("tmp_dir is not UTF-8")
    );
}

#[test]
fn should_match_host_jnu_encoding() {
    // sun.jnu.encoding depends on the host's locale / code page
    utils::assert_same_as_reference_jvm(&[], "samples.system.encoding.SunJnuEncoding", Success);
}

#[rstest]
#[case::inherited(&[], Stdio::piped)]
#[case::null_stdin(&[], Stdio::null)]
#[case::unset(&[("LC_ALL", ""), ("LC_CTYPE", ""), ("LANG", "")], Stdio::piped)]
#[case::c(&[("LC_ALL", "C")], Stdio::piped)]
#[case::c_utf8(&[("LC_ALL", "C.UTF-8")], Stdio::piped)]
#[case::us(&[("LC_ALL", "en_US.UTF-8")], Stdio::piped)]
#[case::latin1(&[("LC_ALL", "en_US.ISO8859-1")], Stdio::piped)]
fn should_match_host_encoding_properties(
    #[case] locale_envs: &[(&str, &str)],
    #[case] stdin: fn() -> Stdio,
) {
    // native.encoding is of the host's locale, as these variables have it on Linux and macOS (a
    // locale that isn't installed falls back to C), or of its code page on Windows. A standard
    // stream that isn't a console has that encoding too, which the standard output and error of
    // a test never are, while the null device counts as a console on Windows.
    let envs = locale_envs
        .iter()
        .map(|(name, value)| (name.to_string(), value.to_string()))
        .collect();
    utils::assert_same_as_reference_jvm_with_stdin(
        "samples.system.encoding.EncodingProperties",
        &envs,
        stdin,
    );
}

#[test]
fn should_take_encodings_from_the_command_line_like_hotspot() {
    // the platform's encodings stay the host's, and stdout.encoding wins over sun.stdout.encoding
    let args = [
        "-Dnative.encoding=UTF-16",
        "-Dsun.jnu.encoding=UTF-16",
        "-Dstdout.encoding=UTF-8",
        "-Dsun.stdout.encoding=ISO-8859-1",
        "-Dsun.stderr.encoding=US-ASCII",
    ];
    let entry = "samples.system.encoding.EncodingProperties";
    let reference = utils::run_reference_jvm(&args, entry);
    utils::assert_with_all_args(
        &args,
        entry,
        &[],
        &reference.stdout,
        &reference.stderr,
        Success,
        reference.exit_code,
        HashMap::default(),
    );
}

#[test]
fn should_match_host_architecture_properties() {
    // os.arch and sun.arch.data.model are the platform's
    utils::assert_same_as_reference_jvm(
        &[],
        "samples.system.archproperties.ArchProperties",
        Success,
    );
}

#[test]
fn should_match_host_unicode_encoding_property() {
    // sun.io.unicode.encoding follows the platform's byte order
    utils::assert_same_as_reference_jvm(
        &[],
        "samples.system.unicodeencoding.UnicodeEncodingProperty",
        Success,
    );
}

#[rstest]
#[case::inherited(&[])]
#[case::c(&[("LC_ALL", "C")])]
#[case::posix(&[("LC_ALL", "POSIX")])]
#[case::c_utf8(&[("LANG", "C.UTF-8")])]
#[case::us(&[("LANG", "en_US.UTF-8")])]
#[case::german(&[("LANG", "de_DE.UTF-8")])]
#[case::messages_differ(&[("LANG", "C.UTF-8"), ("LC_MESSAGES", "POSIX")])]
fn should_match_host_locale_properties(#[case] locale_envs: &[(&str, &str)]) {
    // the host locale: on Linux from these variables (locales that aren't installed fall back to
    // C), on macOS from the preferred languages, and on Windows from the user and UI languages
    let mut envs = ["LC_ALL", "LC_CTYPE", "LC_MESSAGES", "LANG"]
        .into_iter()
        .filter(|_| !locale_envs.is_empty())
        .map(|name| (name.to_string(), String::new()))
        .collect::<HashMap<_, _>>();
    envs.extend(
        locale_envs
            .iter()
            .map(|(name, value)| (name.to_string(), value.to_string())),
    );
    utils::assert_same_as_reference_jvm_with_envs(
        &[],
        "samples.system.localeproperties.LocaleProperties",
        Success,
        envs,
    );
}

#[test]
fn should_find_hosts_by_their_names() {
    // The name of this host, and the addresses of a host by its name: the local host, the
    // addresses of `localhost` in the order of the JDK, an address that is written as numbers,
    // and a name that no host has, which throws `UnknownHostException`. What a system knows
    // of its hosts differs from machine to machine: the output is that of the reference JVM
    // on the same one.
    utils::assert_same_as_reference_jvm(
        &[],
        "samples.network.hostnames.HostNamesExample",
        Success,
    );
}

#[test]
fn should_read_the_environment_of_the_process() {
    // `System.getenv`: a variable by its name, one with an empty value, one with a `=` in its
    // value, one that is not set, a name in lower case, which only Windows finds, and all of
    // them as a map that cannot be changed. The test sets the variables, and the output is
    // that of the reference JVM with the same ones.
    let envs = [
        ("RUSTY_JVM_TEST_ONE", "1"),
        ("RUSTY_JVM_TEST_EMPTY", ""),
        ("RUSTY_JVM_TEST_WITH_EQUALS", "a=b=c"),
    ]
    .into_iter()
    .map(|(name, value)| (name.to_string(), value.to_string()))
    .collect::<HashMap<_, _>>();
    utils::assert_same_as_reference_jvm_with_envs(
        &[],
        "samples.system.getenv.SystemGetenvExample",
        Success,
        envs,
    );
}

#[test]
fn should_match_host_user_properties() {
    // user.name and user.home are the host's
    utils::assert_same_as_reference_jvm(
        &[],
        "samples.system.userproperties.UserProperties",
        Success,
    );
}

#[test]
fn should_take_user_properties_from_the_os() {
    // HotSpot reads the user database and the profile folder, not $HOME, %USERPROFILE% or $USER,
    // but Windows takes %USERNAME% and macOS takes CFFIXED_USER_HOME
    let envs = [
        ("HOME", "/elsewhere/home"),
        ("USERPROFILE", "C:\\elsewhere\\home"),
        ("USER", "someone"),
        ("LOGNAME", "someone"),
        ("USERNAME", "someone"),
        ("CFFIXED_USER_HOME", "/fixed/home"),
    ];
    utils::assert_same_as_reference_jvm_with_envs(
        &[],
        "samples.system.userproperties.UserProperties",
        Success,
        envs.iter()
            .map(|(name, value)| (name.to_string(), value.to_string()))
            .collect(),
    );
}

#[test]
fn should_tell_the_parameters_of_a_method_and_their_annotations() {
    // The names and the flags of the parameters of methods and constructors compiled with
    // `-parameters`, the names that the JDK makes for a method compiled without it, and the
    // annotations of each parameter.
    utils::assert_same_as_reference_jvm(
        &[],
        "samples.reflection.parameters.ReflectedParametersExample",
        ExecutionResult::Success,
    );
}

#[test]
fn should_tell_the_components_of_a_record() {
    // The names, the types, the generic types, the accessors and the annotations of the
    // components of records, a record that has none, and classes that are not records.
    utils::assert_same_as_reference_jvm(
        &[],
        "samples.reflection.records.RecordComponentsExample",
        ExecutionResult::Success,
    );
}

#[test]
fn should_give_the_nest_of_a_class() {
    // The host and the members of a nest, as the class files name them: a name with a dollar
    // makes no nest. A hidden class is in the nest of the class that defined it only if the
    // program asks for it.
    utils::assert_same_as_reference_jvm(
        &[],
        "samples.reflection.nestmembers.NestMembersExample",
        ExecutionResult::Success,
    );
}

#[test]
fn should_define_hidden_classes() {
    // Classes defined at run time: the names of a hidden class and of its arrays, its class
    // data, its nest and its initialization, and a class of Lookup.defineClass
    utils::assert_same_as_reference_jvm(
        &[],
        "samples.reflection.hiddenclass.HiddenClassExample",
        ExecutionResult::Success,
    );
}

#[test]
fn should_throw_what_a_class_loader_threw() {
    // `Class.forName` of a class and of arrays of it with a class loader that throws: the caller
    // gets the exception of the loader, the very same. If the loader returns null or a class of
    // another name, the VM tells that the class was not found.
    utils::assert_same_as_reference_jvm(
        &[],
        "samples.reflection.forname.loaderexception.ExceptionOfClassLoaderExample",
        ExecutionResult::Success,
    );
}

#[test]
fn should_give_the_access_flags_of_classes_and_members() {
    // `accessFlags()` of classes, fields, constructors, methods and parameters, with `strictfp`,
    // which only the class files of old releases have, and of primitive types and arrays, which
    // have no class file. A class of arrays has the access of the class of its elements.
    utils::assert_same_as_reference_jvm(
        &[],
        "samples.reflection.accessflags.AccessFlagsOfReflectionExample",
        ExecutionResult::Success,
    );
}

#[test]
fn should_make_checksums_of_bytes_arrays_and_buffers() {
    // CRC-32, CRC-32C and Adler-32 of one byte, of a part of an array, of a buffer on the heap
    // and of a direct one, and a GZIP stream, whose reader takes its header byte by byte.
    utils::assert_same_as_reference_jvm(
        &[],
        "samples.util.zip.ChecksumsExample",
        ExecutionResult::Success,
    );
}

#[test]
fn should_tell_the_properties_of_the_system_and_of_the_vm() {
    // The name and the version of the system, what the JDK and the VM are, the command line,
    // where native libraries are, and null for a proxy that nobody named.
    utils::assert_same_as_reference_jvm(
        &[],
        "samples.system.properties.SystemPropertiesExample",
        ExecutionResult::Success,
    );
}

#[test]
fn should_return_overridden_system_properties() {
    let args = [
        "-Dother.property=other_value",
        "-Dos.version=42.42.42",
        "-Djava.home=some_dir",
        // paths of the host, such as user.dir, may be outside ASCII
        utils::UTF8_OUTPUT[0],
        utils::UTF8_OUTPUT[1],
        "samples.system.getpropertyexample.SystemGetPropertyExample",
    ];
    let output = get_output_with_raw_args(&args);
    let json: Value = serde_json::from_str(&output).expect("Output is not valid JSON");

    assert_eq!(json["other.property"], "other_value");
    assert_eq!(json["os.version"], "42.42.42");
    assert_eq!(json["java.home"], "some_dir");
}

#[test]
fn should_check_instanceof() {
    assert_success(
        "samples.reflection.trivial.instanceofexample.InstanceOfExample",
        r#"null is instanceof Integer: false
42 is instanceof Integer: true
42 is instanceof Number: true
3.14 is instanceof Double: true
3.14 is instanceof Number: true
3.14 is instanceof Float: false
Hello is instanceof String: true
Hello is instanceof Object: true
[1] is instanceof Object: true
[1, 2] is instanceof Object[]: false
[1, 2, 3] is instanceof int[]: true
[10, 20, 30] is instanceof Object: true
[A, B] is instanceof Object[]: true
[Meow!, Meow!] is instanceof Cat[]: true
[Meow!, Meow!] is instanceof Animal[]: true
[Meow!, Meow!] is instanceof Mammal[]: true
[Meow!, Meow!] is instanceof AbstractMammal[]: true
[Meow!, Woof!] is instanceof Cat[]: false
[Meow!, Woof!] is instanceof Animal[]: true
[Meow!, Woof!] is instanceof Mammal[]: false
[Meow!, Woof!] is instanceof AbstractMammal[]: false
[null] is instanceof List[]: true
[] is instanceof List: true
{} is instanceof Map: true
{} is instanceof AbstractMap: true
[] is instanceof Collection: true
Meow! is instanceof Animal: true
Chirp! is instanceof Animal: true
Chirp! is instanceof Mammal: false
Anonymous mammal says hi! is instanceof Animal: true
"#,
    );
}

#[test]
fn should_support_class_is_assignable_from_method() {
    assert_success(
        "samples.reflection.trivial.isassignablefromexample.IsAssignableFromExample",
        r#"int is assignable from int: true
Integer is assignable from int: false
Number is assignable from Integer: true
double is assignable from int: false
double is assignable from float: false
float is assignable from double: false
double is assignable from Double: false
Double is assignable from double: false
Cat is assignable from Animal: false
Bird is assignable from Animal: false
Bird is assignable from Mammal: false
Animal is assignable from Cat: true
Animal is assignable from Bird: true
Mammal is assignable from Bird: false
Object is assignable from int[]: true
Object is assignable from Integer[]: true
Object[] is assignable from String[]: true
Animal[] is assignable from Cat[]: true
Cat[] is assignable from Animal[]: false
Object[] is assignable from int[]: false
List[] is assignable from ArrayList[]: true
Object is assignable from Object: true
Object is assignable from String: true
String is assignable from Object: false
String is assignable from String: true
Integer is assignable from Integer: true
Integer is assignable from Number: false
Number is assignable from Integer: true
Number is assignable from Number: true
List is assignable from ArrayList: true
ArrayList is assignable from List: false
Map is assignable from HashMap: true
AbstractMap is assignable from HashMap: true
HashMap is assignable from AbstractMap: false
Collection is assignable from HashSet: true
HashSet is assignable from Collection: false
Map is assignable from HashMap: true
Animal is assignable from Dog: true
Animal is assignable from : true
"#,
    );
}

#[test]
fn should_support_dup_x2_opcode() {
    assert_success("samples.opcodes.dup_x2.DupX2GeneratedExample", "1260.0\n");
}

#[test]
fn should_support_pop2_opcode() {
    assert_success("samples.opcodes.pop2.Pop2GeneratedExample", "1000\n");
}

#[test]
fn should_support_nop_opcode() {
    assert_success("samples.opcodes.nop.NopGeneratedExample", "12\n");
}

#[test]
fn should_support_dup2_x1_opcode() {
    assert_success("samples.opcodes.dup2_x1.Dup2_X1GeneratedExample", "21321\n");
}

#[test]
fn should_support_dup2_x2_opcode() {
    assert_success(
        "samples.opcodes.dup2_x2.Dup2_X2GeneratedExample",
        "214321\n",
    );
}

#[test]
fn should_support_swap_opcode() {
    assert_success("samples.opcodes.swap.SwapGeneratedExample", "2\n");
}

/// A `long` or `double` field reached through a `MethodHandle` must read and write the same value
/// the field access opcodes do. The two spellings kept their chunks in opposite orders, so wide
/// values came back with their halves swapped; each case below pairs a handle access with a direct
/// one, since a handle-only round trip hides that.
#[test]
fn should_access_wide_fields_through_method_handles() {
    assert_success(
        "samples.reflection.methodhandlewidefields.MethodHandleWideFields",
        r#"instance long get:   123456789abcdef
instance long set:   fedcba9876543211
instance double get: 12.5
instance double set: -0.75
static long get:     123456789abcdef
static long set:     fedcba9876543211
static double get:   12.5
static double set:   -0.75
instance int get:    42
instance int set:    7
"#,
    );
}

#[test]
fn should_call_what_a_method_handle_is_of_every_time_it_is_called() {
    // A call through a method handle goes by what the member of the handle was resolved to,
    // which is read off the handle by where it is, with no name looked up. Handles are called
    // many times each: of a static method, of a method of the class of the object, on three
    // classes in turn, of the method of a superclass, of a constructor, two bound to an object
    // each, one of a class that is initialized at its first call and not when it is made, of a
    // field, of a method that throws every other time, one that its own method calls, two
    // called by four threads at once, and handles made and dropped between collections. Strings
    // are put together, which a handle does. Output matches the reference JVM.
    assert_success(
        "samples.reflection.methodhandlecalls.MethodHandleCallsExample",
        r#"a static method, a thousand times: 999000; one of four kinds of arguments, five hundred times: 549755814139500
a method of the class of the object, on three classes in turn: 2331, named shape square shape
the method of the superclass, asked of a square a hundred times: shape
a constructor, five hundred times: made 500, each its own true, numbered up to 124750
two handles bound to an object each, a thousand times: -2000
a handle of a class that is not initialized is made
Late is initialized
and called a hundred times: 9900
a field read and written three hundred times: 2576980422450
a method that throws every other time: returned 9900, threw 100 times, the last odd 199
a handle that its own method calls, forty deep, twenty times: 800
two handles called by four threads at once: 1005000, failed 0
handles made and dropped between collections, and one kept: 9975
strings put together three hundred times: 11921 1447040026, the last a299
"#,
    );
}

#[test]
fn should_call_what_the_class_of_the_object_has_for_a_reflected_method() {
    // A method called by reflection or by a handle runs what the class of the object has for
    // it, as a call written in the program does: the method of a subclass that overrides it,
    // an abstract method, a method of an interface, its default and the method a class has in
    // its place. A final and a private method run as they are, the private one of the class
    // that was asked and not one of that name in the class of the object, and a static method
    // takes no object, whether one comes with the call or none. The first part runs before
    // anything of java.lang.invoke is used, when the JDK calls a method by a native of the VM;
    // the second after a lambda, when it calls by method handles; the third calls handles of
    // methods of an interface, one of them made of a Method. Output matches the reference JVM.
    assert_success(
        "samples.reflection.dispatch.ReflectionDispatchExample",
        r#"a method a subclass overrides: square shape
an abstract method: 4 3
a method of an interface: a square of 2 a triangle
its default, and a class that has its own: hello from a square of 2 a triangle greets
a final method: fixed in Shape
a private method, of the class asked: secret of Shape
a static method, with no object and with one: 2 2
arguments, and what the class of the object has: 114 1099511627769
a method of Object: Square[2]
a constructor: Square[7] square 3
three hundred calls on two classes in turn: 47250
a lambda has run
a method a subclass overrides: a square a shape
an abstract method: 4 3
a method of an interface: square 2 triangle
its default, and a class that has its own: welcome to square 2 a triangle welcomes
a final method: still in Shape
a private method, of the class asked: hidden in Shape
a static method, with no object and with one: 30 30
a method of Object: true false
three hundred calls on two classes in turn: 3450
a handle of a method of an interface: square 2 triangle
of its default, and a class that has its own: welcome to square 2 a triangle welcomes
a handle made of a Method of an interface: a square of 2
three hundred calls of two handles on two classes in turn: 3450
"#,
    );
}

#[test]
fn should_hold_the_objects_among_the_arguments_of_a_handle_call() {
    // A call of a method handle is written with the types of its arguments, and the constant of
    // the call keeps which of them are references: by that the VM holds the objects while the
    // call gets to its method, and reads no descriptor for a call. A handle is called with
    // eight arguments, objects among an int, a long, a double and a float, all made for the
    // call, and the class of its method collects the heap in its initializer before the method
    // takes them. Handles of five shapes of arguments are called a hundred times, a method
    // collects before it reads a string made for the call, a handle is called on an object and
    // bound to one, and a variable is set by its handle with collections in between. Output
    // matches the reference JVM.
    assert_success(
        "samples.reflection.methodhandlearguments.MethodHandleArgumentsExample",
        r#"Late is initialized, after a collection
made for the call 7 1099511627776 samples.reflection.methodhandlearguments.MethodHandleArgumentsExample$Box 2.5 3:3 0.5 end
two hundred calls with eight arguments: 8060
a hundred rounds of five shapes of arguments: 85040352483590 ababnoneababnoneababnoneababnone
on an object, with a collection in the method: <held>257698037760 [bound]5
a variable set by its handle fifty times: v49 true 7
"#,
    );
}

#[test]
fn should_work_with_method_handle() {
    assert_success(
        "samples.reflection.methodhandleexample.MethodHandleExample",
        r#"MethodHandles Lookup: samples.reflection.methodhandleexample.MethodHandleExample
------- findStatic (Arrays.toString) -------
(int[])String - MethodHandle(int[])String: [1, 2, 3]
------- findVirtual (String.regionMatches) -------
(boolean,int,String,int,int)boolean - MethodHandle(String,boolean,int,String,int,int)boolean: true
------- findSpecial (Parent.testMethod) -------
()String - MethodHandle(Child)String: Parent method invoked
------- findConstructor (ArrayList) -------
()void - MethodHandle()ArrayList: [1337]
------- findConstructor (StringBuilder(String)) -------
(String)void - MethodHandle(String)StringBuilder: 1 + 1 = 2
------- findGetter / findSetter (SampleClass.value) -------
(SampleClass)int - MethodHandle(SampleClass)int: 42
------- findStaticGetter / findStaticSetter (staticValue) -------
()int - MethodHandle()int: 500
------- findVarHandle (SampleClass.value) -------
(SampleClass)int - null: 99
------- findStaticVarHandle (staticValue) -------
()int - null: 1000
------- arrayElementVarHandle (int[] array elements) -------
(SampleClass)int - null: 200
Modified array: [100, 200, 300, 40, 50]
------- bindTo (String.length) -------
()int - MethodHandle()int: 26
"#,
    )
}

#[test]
fn should_support_class_is_instance_method() {
    assert_success(
        "samples.reflection.trivial.classisinstanceexample.ClassIsInstanceExample",
        r#"null is instance of Integer.class: false
42 is instance of Integer.class: true
42 is instance of Number.class: true
3.14 is instance of Double.class: true
3.14 is instance of Number.class: true
3.14 is instance of Float.class: false
Hello is instance of String.class: true
Hello is instance of Object.class: true
[1] is instance of Object.class: true
[1, 2] is instance of Object[].class: false
[1, 2, 3] is instance of int[].class: true
[10, 20, 30] is instance of Object.class: true
[A, B] is instance of Object[].class: true
[Meow!, Meow!] is instance of Cat[].class: true
[Meow!, Meow!] is instance of Animal[].class: true
[Meow!, Meow!] is instance of Mammal[].class: true
[Meow!, Meow!] is instance of AbstractMammal[].class: true
[Meow!, Woof!] is instance of Cat[].class: false
[Meow!, Woof!] is instance of Animal[].class: true
[Meow!, Woof!] is instance of Mammal[].class: false
[Meow!, Woof!] is instance of AbstractMammal[].class: false
[null] is instance of List[].class: true
[] is instance of List.class: true
{} is instance of Map.class: true
{} is instance of AbstractMap.class: true
[] is instance of Collection.class: true
Meow! is instance of Animal.class: true
Chirp! is instance of Animal.class: true
Chirp! is instance of Mammal.class: false
Anonymous mammal says hi! is instance of Animal.class: true
"#,
    )
}

#[test]
fn should_support_unsafe_put_reference_volatile() {
    assert_success(
        "samples.jdkinternal.unsafe.putreferencevolatile.UnsafePutReferenceVolatileExample",
        "[5000000000, 5000000001, 5000000002]\n",
    );
}

// This test class is put to java.lang package for calling package-private method
// It's not so nice but a bad test is better than no test
#[test]
fn should_support_system_get_constant_pool() {
    assert_success(
        "java.lang.ConstantPoolExample",
        r#"Constant pool size: 15
1: CLASS ()
2: UTF8 (java/lang/SuppressWarnings)
3: CLASS ()
4: UTF8 (java/lang/Object)
5: CLASS ()
6: UTF8 (java/lang/annotation/Annotation)
7: UTF8 (value)
8: UTF8 (()[Ljava/lang/String;)
9: UTF8 (SourceFile)
10: UTF8 (SuppressWarnings.java)
11: UTF8 (RuntimeVisibleAnnotations)
12: UTF8 (Ljava/lang/annotation/Retention;)
13: UTF8 (Ljava/lang/annotation/RetentionPolicy;)
14: UTF8 (SOURCE)
"#,
    );
}

#[test]
fn should_support_assertions() {
    utils::assert_with_all_args(
        &["-ea"],
        "samples.javacore.assertions.trivial.AssertionExample",
        &[],
        "Assertions: enabled\n",
        "",
        Success,
        0,
        HashMap::default(),
    );
}

// Classes `AssertionStatusExample` reports on, as it names them
const EXAMPLE: &str = "AssertionStatusExample";
const SAME_PACKAGE: &str = "SamePackageAssertions";
const SUB_PACKAGE: &str = "sub.SubPackageAssertions";
const NESTED: &str = "AssertionStatusExample.Nested";
const STRING: &str = "String";

/// Output of `AssertionStatusExample` when the classes in `enabled` have assertions enabled
fn assertion_status_output(enabled: &[&str]) -> String {
    let desired = |class: &str| enabled.contains(&class);
    let mut output = String::new();
    for class in [EXAMPLE, SAME_PACKAGE, SUB_PACKAGE, NESTED] {
        // javac makes the asserts of a nested class follow its top-level class
        let top_level = if class == NESTED { EXAMPLE } else { class };
        output += &format!(
            "{class}: desired {}, assert run {}\n",
            desired(class),
            desired(top_level)
        );
    }
    for class in [STRING, "int", "int[]"] {
        output += &format!("{class}: desired {}\n", desired(class));
    }
    // the class loader starts from the same options, so only LateAssertions changes
    output += "-- after setClassAssertionStatus(LateAssertions, true)\n";
    for class in [EXAMPLE, SAME_PACKAGE, SUB_PACKAGE, NESTED] {
        output += &format!("{class}: desired {}\n", desired(class));
    }
    output += "LateAssertions: desired true, assert run true\n";
    output
}

#[rstest]
#[case::by_default(&[], &[])]
#[case::ea(&["-ea"], &[EXAMPLE, SAME_PACKAGE, SUB_PACKAGE, NESTED])]
#[case::enableassertions(&["-enableassertions"], &[EXAMPLE, SAME_PACKAGE, SUB_PACKAGE, NESTED])]
#[case::ea_then_da(&["-ea", "-da"], &[])]
#[case::package_and_subpackages(&["-ea:samples.javacore.assertions.status..."], &[EXAMPLE, SAME_PACKAGE, SUB_PACKAGE, NESTED])]
#[case::subpackage(&["-ea:samples.javacore.assertions.status.sub..."], &[SUB_PACKAGE])]
#[case::class(&["-ea:samples.javacore.assertions.status.SamePackageAssertions"], &[SAME_PACKAGE])]
#[case::nested_class(&["-ea:samples.javacore.assertions.status.AssertionStatusExample$Nested"], &[NESTED])]
#[case::outer_class_not_nested(&["-ea:samples.javacore.assertions.status.AssertionStatusExample"], &[EXAMPLE])]
#[case::package_name_without_dots_is_a_class(&["-ea:samples.javacore.assertions.status"], &[])]
#[case::root_package(&["-ea:samples..."], &[EXAMPLE, SAME_PACKAGE, SUB_PACKAGE, NESTED])]
#[case::empty_name(&["-ea:"], &[])]
#[case::package_more_specific_than_default(&["-ea", "-da:samples.javacore.assertions.status.sub..."], &[EXAMPLE, SAME_PACKAGE, NESTED])]
#[case::class_more_specific_than_package(&["-da:samples...", "-ea:samples.javacore.assertions.status.SamePackageAssertions"], &[SAME_PACKAGE])]
#[case::later_option_wins(&["-ea:samples...", "-da:samples..."], &[])]
#[case::unnamed_package(&["-ea:..."], &[])]
#[case::esa(&["-esa"], &[STRING])]
#[case::esa_then_dsa(&["-esa", "-dsa"], &[])]
#[case::system_package(&["-ea:java.lang..."], &[STRING])]
#[case::system_class(&["-ea:java.lang.String"], &[STRING])]
#[case::long_forms(&["-enableassertions:samples...", "-disableassertions:samples.javacore.assertions.status.SamePackageAssertions", "-enablesystemassertions"], &[EXAMPLE, SUB_PACKAGE, NESTED, STRING])]
fn should_resolve_assertion_status_like_hotspot(
    #[case] options: &[&str],
    #[case] enabled: &[&str],
) {
    const ENTRY: &str = "samples.javacore.assertions.status.AssertionStatusExample";
    let expected = assertion_status_output(enabled);
    assert_eq!(
        utils::run_reference_jvm(options, ENTRY).stdout,
        expected,
        "the reference JVM disagrees with the expectation for {options:?}"
    );
    utils::assert_with_all_args(
        options,
        ENTRY,
        &[],
        &expected,
        "",
        Success,
        0,
        HashMap::default(),
    );
}

#[test]
fn should_support_lazy_static_initialization() {
    assert_success(
        "samples.fields.staticinitialization.lazy.LazyInitializationExample",
        r#"LazyInitializationExample class loaded.
Before accessing LazyHolder.VALUE
Triggering another method, but NOT accessing LazyHolder.
Now accessing LazyHolder.VALUE: LazyHolder class loaded.
Initializing VALUE...
Lazy Loaded Value
Accessing LazyHolder.VALUE again: Lazy Loaded Value
"#,
    );
}

#[test]
fn should_support_child_via_parent_static_init() {
    assert_success(
        "samples.javacore.abstractclasses.abstractclassstaticinit.AbstractClassStaticInitExample",
        r#"Abstract static init
Data constructor
Data getValue
42
"#,
    );
}

#[test]
fn should_support_trivial_operations_on_enums() {
    assert_success(
        "samples.javacore.enums.trivial.EnumsExample",
        r#"FormatStyle values: [FULL, LONG, MEDIUM, SHORT]
FormatStyle.MEDIUM name: MEDIUM
FormatStyle.MEDIUM ordinal: 2
medium == anotherMedium: true
"#,
    );
}

#[test]
fn should_work_with_tricky_enums() {
    assert_success(
        "samples.javacore.enums.tricky.TrickyEnumsExample",
        r#"ONE = I'm the ONE!
TWO = I'm the Second!
THREE = I'm a Loser
"#,
    );
}

#[test]
fn should_support_class_get_nest_host() {
    assert_success(
        "samples.reflection.trivial.classgetnesthostexample.ClassGetNestHostExample",
        r#"ClassGetNestHostExample (class samples.reflection.trivial.classgetnesthostexample.ClassGetNestHostExample): class samples.reflection.trivial.classgetnesthostexample.ClassGetNestHostExample
NestedClass (class samples.reflection.trivial.classgetnesthostexample.ClassGetNestHostExample$NestedClass): class samples.reflection.trivial.classgetnesthostexample.ClassGetNestHostExample
InnerClass (class samples.reflection.trivial.classgetnesthostexample.ClassGetNestHostExample$InnerClass): class samples.reflection.trivial.classgetnesthostexample.ClassGetNestHostExample
LocalClass (class samples.reflection.trivial.classgetnesthostexample.ClassGetNestHostExample$1LocalClass): class samples.reflection.trivial.classgetnesthostexample.ClassGetNestHostExample
Runnable (class samples.reflection.trivial.classgetnesthostexample.ClassGetNestHostExample$1): class samples.reflection.trivial.classgetnesthostexample.ClassGetNestHostExample
InnerInterface (class samples.reflection.trivial.classgetnesthostexample.ClassGetNestHostExample$2): class samples.reflection.trivial.classgetnesthostexample.ClassGetNestHostExample
A lambda 1 (class samples.reflection.trivial.classgetnesthostexample.ClassGetNestHostExample$$Lambda/0x0000): class samples.reflection.trivial.classgetnesthostexample.ClassGetNestHostExample
A lambda 2 (class samples.reflection.trivial.classgetnesthostexample.ClassGetNestHostExample$$Lambda/0x0000): class samples.reflection.trivial.classgetnesthostexample.ClassGetNestHostExample
String (class java.lang.String): class java.lang.String
int (int): int
ClassGetNestHostExample[] (class [Lsamples.reflection.trivial.classgetnesthostexample.ClassGetNestHostExample;): class [Lsamples.reflection.trivial.classgetnesthostexample.ClassGetNestHostExample;
"#,
    );
}

#[test]
fn should_support_reflection_are_nest_mates() {
    assert_success(
        "samples.reflection.trivial.arenestmatesexample.ReflectionAreNestMatesExample",
        r#"class samples.reflection.trivial.arenestmatesexample.ReflectionAreNestMatesExample and class samples.reflection.trivial.arenestmatesexample.ReflectionAreNestMatesExample are nest mates: true
class samples.reflection.trivial.arenestmatesexample.ReflectionAreNestMatesExample and class samples.reflection.trivial.arenestmatesexample.ReflectionAreNestMatesExample$NestedClass are nest mates: true
class samples.reflection.trivial.arenestmatesexample.ReflectionAreNestMatesExample and class samples.reflection.trivial.arenestmatesexample.ReflectionAreNestMatesExample$InnerClass are nest mates: true
class samples.reflection.trivial.arenestmatesexample.ReflectionAreNestMatesExample$NestedClass and class samples.reflection.trivial.arenestmatesexample.ReflectionAreNestMatesExample$InnerClass are nest mates: true
class samples.reflection.trivial.arenestmatesexample.ReflectionAreNestMatesExample and class samples.reflection.trivial.arenestmatesexample.ReflectionAreNestMatesExample$1LocalClass are nest mates: true
class samples.reflection.trivial.arenestmatesexample.ReflectionAreNestMatesExample and class samples.reflection.trivial.arenestmatesexample.ReflectionAreNestMatesExample$1 are nest mates: true
class samples.reflection.trivial.arenestmatesexample.ReflectionAreNestMatesExample and class samples.reflection.trivial.arenestmatesexample.ReflectionAreNestMatesExample$2 are nest mates: true
class samples.reflection.trivial.arenestmatesexample.ReflectionAreNestMatesExample$1 and class samples.reflection.trivial.arenestmatesexample.ReflectionAreNestMatesExample$2 are nest mates: true
class samples.reflection.trivial.arenestmatesexample.ReflectionAreNestMatesExample and class samples.reflection.trivial.arenestmatesexample.ReflectionAreNestMatesExample$$Lambda/0x0000 are nest mates: true
class samples.reflection.trivial.arenestmatesexample.ReflectionAreNestMatesExample and class samples.reflection.trivial.arenestmatesexample.ReflectionAreNestMatesExample$$Lambda/0x0000 are nest mates: true
class samples.reflection.trivial.arenestmatesexample.ReflectionAreNestMatesExample and class java.lang.String are nest mates: false
class samples.reflection.trivial.arenestmatesexample.ReflectionAreNestMatesExample and class [Lsamples.reflection.trivial.arenestmatesexample.ReflectionAreNestMatesExample; are nest mates: false
"#,
    );
}

#[test]
fn should_support_class_for_name_method() {
    assert_success(
        "samples.reflection.trivial.forname.ClassForNameExample",
        r#">>> First static block executed
Loaded class: samples.reflection.trivial.forname.First (initialized=true)
Loaded class: samples.reflection.trivial.forname.Second (initialized=false)
ClassNotFoundException: samples.reflection.trivial.forname.NonExisting - java.lang.ClassNotFoundException: samples.reflection.trivial.forname.NonExisting
"#,
    );
}

#[test]
fn should_calling_parent_static_method_via_child_class() {
    assert_success(
        "samples.inheritance.staticmethod.ParentStaticMethodCalledViaChild",
        "Parent method called\n",
    );
}

#[test]
fn should_calling_parent_static_block_before_child() {
    assert_success(
        "samples.inheritance.parentstaticinit.InitParentStaticBlockBeforeChild",
        r#"Parent static block
Child static block
Child method called
"#,
    );
}

#[test]
fn should_call_static_init_before_constructor_invocation() {
    assert_success(
        "samples.staticinit.byconstructor.StaticInitializationByConstructorExample",
        r#"main starts
SomeClass static block
SomeClass constructor
main ends
"#,
    );
}

#[test]
fn should_init_only_parent_class_when_its_field_is_accessed() {
    assert_success(
        "samples.staticinit.parentstaticfield.OnlyTheClassThatDeclaresStaticFieldIsInitialized",
        r#"main starts
1729
main ends
"#,
    );
}

#[test]
fn should_call_static_init_by_method_handle() {
    assert_success(
        "samples.staticinit.bymethodhandle.MethodHandleStaticInitCases",
        r#"Main method started
=== Case 1: Invoking a static method (triggers initialization) ===
MethodHandle obtained, but class not initialized yet
Static block executed: Class1 initialized
Class1: Static method invoked

=== Case 2: Invoking a constructor (triggers initialization) ===
Constructor MethodHandle obtained, but class not initialized yet
Static block executed: Class2 initialized
Class2: Constructor executed

=== Case 3: Accessing a static field getter (triggers initialization) ===
Static field MethodHandle obtained, but class not initialized yet
Static block executed: Class3 initialized
Static field value: 42

=== Case 4: Accessing a static field setter (triggers initialization) ===
Static field setter MethodHandle obtained, but class not initialized yet
Static block executed: Class4 initialized
Initial STATIC_FIELD value: 10
Updated STATIC_FIELD: 100

Main method complete
"#,
    );
}

#[test]
fn should_not_initialize_super_interfaces() {
    assert_success(
        "samples.staticinit.interfaceinitializationdoesnotinitializesuperinterfaces.InterfaceInitializationDoesNotInitializeSuperinterfaces",
        r#"main starts
1
j=3
jj=4
3
main ends
"#,
    );
}

#[test]
fn should_use_static_fields_from_parents() {
    assert_success(
        "samples.staticinit.parentstaticfieldaccess.StaticFieldAccessFromParentExample",
        r#"PARENT_FIELD: 1
CHILD_FIELD: 2
PARENT_INTERFACE_FIELD: 3
CHILD_INTERFACE_FIELD: 4
"#,
    );
}

#[test]
fn should_not_call_static_block_for_const_fields_should_call_for_non_constant() {
    assert_success(
        "samples.staticinit.const_vs_nonconst_fields.ConstVsNonConstFieldsExample",
        r#"CONST_INT_FIELD: 1337
CONST_STRING_FIELD: Hello, Constant!
COMPILE_TIME_CONST_FILED: 12.56
CONST_FILED_FROM_ANOTHER_CLASS: 25.12
NonConst1 static block
NON_CONST_INT_FIELD: 1337
NonConst2 static block
NON_CONST_STRING_FIELD: Hello, Non-Constant!
NonConst3 static block
RUNTIME_INITIALIZED_NON_CONST_FILED: 42
NonConst4 static block
NON_CONST_FILED_DEPENDS_ON_ANOTHER: 12.56
NonConst5 static block
NON_CONST_FILED_DEPENDS_ON_ANOTHER_CLASS: 25.12
NonConst6 static block
NON_CONST_FILED_CONDITIONAL: 10
NonConst7 static block
NON_CONST_FILED_ASSIGNED_IN_STATIC_BLOCK: 1337
"#,
    );
}

#[test]
fn should_skip_initialization_of_child_static_field_from_parent() {
    assert_success(
        "samples.staticinit.child_field_in_parent_block_accessed_by_child.ChildFieldInParentBlockAccessedByChild",
        r#"entering main
Parent static block
Child static block
null-parent-child
exiting main
"#,
    );
}

#[test]
fn should_perform_initialization_of_child_static_field_when_called_from_parent() {
    assert_success(
        "samples.staticinit.child_field_in_parent_block_accessed_by_parent.ChildFieldInParentBlockAccessedByParent",
        r#"entering main
Parent static block
Child static block
null-child-parent
exiting main
"#,
    );
}

#[test]
fn should_use_value_from_child_static_block() {
    assert_success(
        "samples.staticinit.initialized_child_field_in_parent_block_accessed_by_child.InitializedChildFieldInParentBlockAccessedByChild",
        r#"entering main
Parent static block
Child static block
initial-child
exiting main
"#,
    );
}

#[test]
fn should_perform_initialization_of_child_static_field_and_parent_when_called_from_parent() {
    assert_success(
        "samples.staticinit.initialized_child_field_in_parent_block_accessed_by_parent.InitializedChildFieldInParentBlockAccessedByParent",
        r#"entering main
Parent static block
Child static block
initial-child-parent
exiting main
"#,
    );
}

#[test]
fn should_return_random_number() {
    assert_success("samples.javautil.random.RandomExample", "666\n");
}

#[test]
fn should_report_finite_runtime_max_memory() {
    assert_success(
        "samples.runtime.maxmemory.RuntimeMaxMemory",
        "positive=true\n\
        finite=true\n\
        total within max=true\n\
        free within total=true\n",
    );
}

const MAX_HEAP_SIZE_EXAMPLE: &str = "samples.runtime.maxmemory.MaxHeapSizeExample";

#[rstest]
#[case::with_a_suffix(&["-Xmx64m"])]
#[case::in_hexadecimal(&["-Xmx0x4000000"])]
#[case::the_last_of_them(&["-Xmx1m", "-Xmx64m"])]
fn should_report_xmx_as_runtime_max_memory(#[case] jvm_options: &[&str]) {
    // `-Xmx` sets what `Runtime.maxMemory()` reports, in bytes. HotSpot's G1 reports the same for
    // a size like this one, a multiple of its heap's alignment; it rounds any other up to one.
    utils::assert_with_all_args(
        jvm_options,
        MAX_HEAP_SIZE_EXAMPLE,
        &[],
        "67108864\n",
        "",
        Success,
        0,
        HashMap::default(),
    );
}

#[rstest]
#[case::not_a_size("-Xmx1x", "Invalid maximum heap size: -Xmx1x")]
#[case::zero("-Xmx0", "Invalid maximum heap size: -Xmx0")]
#[case::too_small("-Xmx1m", "Too small maximum heap")]
fn should_reject_an_invalid_maximum_heap_size(#[case] option: &str, #[case] message: &str) {
    // HotSpot's messages
    utils::assert_with_all_args(
        &[option],
        MAX_HEAP_SIZE_EXAMPLE,
        &[],
        "",
        &format!("VM execution failed: Execution Error: {message}\n"),
        utils::ExecutionResult::Failure,
        1,
        HashMap::default(),
    );
}

#[rstest]
#[case::xms(&["-Xms16m", "-Xmx64m"], 16 << 20, 64 << 20)]
#[case::the_last_of_them(&["-Xms1m", "-Xmx64m", "-Xms0x1000000"], 16 << 20, 64 << 20)]
#[case::xms_as_much_as_xmx(&["-Xms32m", "-Xmx32m"], 32 << 20, 32 << 20)]
#[case::no_xms(&["-Xmx64m"], 8 << 20, 64 << 20)]
#[case::an_xms_of_zero(&["-Xms16m", "-Xms0", "-Xmx64m"], 8 << 20, 64 << 20)]
#[case::no_xms_and_a_smaller_xmx(&["-Xmx4m"], 4 << 20, 4 << 20)]
fn should_start_the_heap_with_what_xms_says(
    #[case] jvm_options: &[&str],
    #[case] initial: u64,
    #[case] maximum: u64,
) {
    // `-Xms` sets what the heap starts with, which `Runtime.totalMemory()` reports, as on
    // HotSpot: the last of them counts, and one of zero is as good as none. Without one the heap
    // starts with 8 megabytes, or with its maximum if that is less. Whatever it starts with, a
    // collection never leaves it with less: it grows with what the program keeps, up to the
    // maximum, and comes back to where it started.
    let stays_and_grows = !(initial == maximum);
    utils::assert_with_all_args(
        jvm_options,
        "samples.runtime.maxmemory.InitialHeapSizeExample",
        &[],
        &format!(
            "starts with {initial} of at most {maximum}\n\
             stays there with nothing to keep: true\n\
             grows with what is kept: {stays_and_grows}\n\
             and comes back, to no less than it started with: true\n"
        ),
        "",
        Success,
        0,
        HashMap::default(),
    );
}

#[test]
fn should_raise_the_default_maximum_heap_to_xms() {
    // An `-Xms` above the maximum the heap has by default raises that maximum, as on HotSpot:
    // the heap starts at a terabyte here, which no machine this runs on has four of.
    utils::assert_with_all_args(
        &["-Xms1t"],
        MAX_HEAP_SIZE_EXAMPLE,
        &[],
        "1099511627776\n",
        "",
        Success,
        0,
        HashMap::default(),
    );
}

#[rstest]
#[case::not_a_size(&["-Xms1x"], "Invalid initial heap size: -Xms1x")]
#[case::too_small(&["-Xms512k"], "Too small initial heap")]
#[case::above_the_maximum(
    &["-Xms64m", "-Xmx32m"],
    "Initial heap size set to a larger value than the maximum heap size"
)]
fn should_reject_an_invalid_initial_heap_size(#[case] options: &[&str], #[case] message: &str) {
    // HotSpot's messages
    utils::assert_with_all_args(
        options,
        MAX_HEAP_SIZE_EXAMPLE,
        &[],
        "",
        &format!("VM execution failed: Execution Error: {message}\n"),
        utils::ExecutionResult::Failure,
        1,
        HashMap::default(),
    );
}

#[test]
fn should_work_with_records() {
    assert_success(
        "samples.javacore.recordexample.RecordExample",
        r#"one: Rcd[first=10, second=20]
two: Rcd[first=100, second=200]
three: Rcd[first=10, second=20]
hashOne: 330
hashTwo: 3300
hashThree: 330
Rcd[first=10, second=20] equals Rcd[first=100, second=200]: false
Rcd[first=10, second=20] equals Rcd[first=10, second=20]: true
"#,
    );
}

#[test]
fn should_support_constant_call_site() {
    assert_success(
        "samples.reflection.constantcallsiteexample.ConstantCallSiteExample",
        "Hello from CallSite!\n",
    );
}

#[test]
fn should_support_mutable_call_site() {
    assert_success(
        "samples.reflection.mutablecallsiteexample.MutableCallSiteExample",
        "Hello from targetMethod1!\nHello from targetMethod2!\n",
    );
}

#[test]
fn should_map_library_name() {
    assert_success(
        "samples.system.maplibraryname.MapLibraryNameExample",
        &format!("{}\n", map_library_name("name")),
    );
}

#[test]
fn should_return_default_filesystem() {
    let expected = if cfg!(windows) {
        r#"Default FileSystem class: WindowsFileSystem
FileSystem provider: sun.nio.fs.WindowsFileSystemProvider
Separator: \
Supported file attribute views:[acl, basic, dos, owner, user]
Is open: true
Is read-only: false
"#
    } else if cfg!(target_os = "macos") {
        r#"Default FileSystem class: MacOSXFileSystem
FileSystem provider: sun.nio.fs.MacOSXFileSystemProvider
Separator: /
Supported file attribute views:[basic, owner, posix, unix, user]
Is open: true
Is read-only: false
"#
    } else if cfg!(target_os = "linux") {
        r#"Default FileSystem class: LinuxFileSystem
FileSystem provider: sun.nio.fs.LinuxFileSystemProvider
Separator: /
Supported file attribute views:[basic, dos, owner, posix, unix, user]
Is open: true
Is read-only: false
"#
    } else {
        unreachable!("Unsupported OS")
    };

    assert_success(
        "samples.filesystem.getdefaultfilesystem.GetDefaultFileSystem",
        &format!("{}", expected),
    );
}

#[test]
fn should_print_out_program_args() {
    assert_success_with_args(
        "samples.system.programargs.ProgramArgsExample",
        &["Hello", "from", "Java", "!"],
        "[Hello, from, Java, !]\n",
    );
}

#[test]
fn should_handle_operand_stack_overflow() {
    assert_failure(
        "samples.invalidprograms.operandstackoverflow.OperandStackOverflowExample",
        r#"VM execution failed: Execution Error: Reason: Execution Error: Exceeded max stack size; Current Frame: StackFrame { method_name: "returnInt:()I", pc: 5, ex_pc: None, locals: [], operand_stack: Stack { max_size: 2, data: [10, 20] }, bytecode_ref: [18, 7, 18, 8, 18, 9, 172], current_class_name: "samples/invalidprograms/operandstackoverflow/OperandStackOverflowExample", line_numbers: {}, exception_table: ExceptionTable { table: [] } }
"#,
    );
}

#[test]
fn should_throw_for_invokespecial_of_a_private_method_on_null() {
    // Hand-made bytecode (see `utils/classfile_generators`): a class file of Java 8, in which
    // a private method is called by `invokespecial`, as the javac of that release has it. JVMS
    // §6.5: a call on null throws `NullPointerException` at the instruction, and the method
    // does not run, whether it looks at its object or not. A loop makes fifty such calls on an
    // object and fifty on null, and one call of each of two methods writes the message of the
    // exception, the method on top of its stack trace and how many frames it has: those of the
    // method that calls. Output matches the reference JVM verbatim.
    assert_success(
        "samples.opcodes.invokespecial.InvokespecialOnNullGeneratedExample",
        "600\n\
         50000\n\
         Cannot invoke \"samples.opcodes.invokespecial.InvokespecialOnNullGeneratedExample.five()\" because \"<parameter1>\" is null\n\
         fiveOnce\n\
         2\n\
         Cannot invoke \"samples.opcodes.invokespecial.InvokespecialOnNullGeneratedExample.seven()\" because \"<parameter1>\" is null\n\
         sevenOnce\n\
         2\n",
    );
}

#[test]
fn should_throw_for_monitorexit_of_a_monitor_the_frame_never_entered() {
    // Hand-made bytecode (see `utils/classfile_generators`): `aload_0; monitorexit; return` on an
    // object the method never entered. JVMS §6.5: `IllegalMonitorStateException`, thrown at the
    // instruction so that the caller's handler catches it, and without a message, as HotSpot's.
    assert_success(
        "samples.invalidprograms.unownedmonitorexit.UnownedMonitorExitExample",
        "java.lang.IllegalMonitorStateException\n",
    );
}

#[test]
fn should_propagate_exceptions_out_of_vm_initiated_calls() {
    // Java code the VM calls on its own, a class initializer, a reflected method, a lambda's
    // target, may throw; the exception reaches the code that caused the call, catchable there:
    // wrapped in ExceptionInInitializerError unless it is an Error, with the class left erroneous
    // so that every later use fails with HotSpot's NoClassDefFoundError and its cause, which a
    // subclass of the broken class records as well, and which renders the exception from its class
    // name and message without calling its toString, overridden to throw or to use the class from
    // another thread; through Class.forName, which initializes from a native; and as
    // InvocationTargetException from Method.invoke. Output matches the reference JVM verbatim.
    assert_success(
        "samples.javacore.nestedexceptions.NestedExceptionsExample",
        r#"first use: java.lang.ExceptionInInitializerError caused by java.lang.IllegalStateException: broken <clinit>
second use: java.lang.NoClassDefFoundError: Could not initialize class samples.javacore.nestedexceptions.NestedExceptionsExample$Broken caused by java.lang.ExceptionInInitializerError: Exception java.lang.IllegalStateException: broken <clinit> [in thread "main"]
error in initializer: samples.javacore.nestedexceptions.NestedExceptionsExample$InitError: error in <clinit>
subclass of the broken class: java.lang.NoClassDefFoundError: Could not initialize class samples.javacore.nestedexceptions.NestedExceptionsExample$Broken caused by java.lang.ExceptionInInitializerError: Exception java.lang.IllegalStateException: broken <clinit> [in thread "main"]
subclass of the broken class, second use: java.lang.NoClassDefFoundError: Could not initialize class samples.javacore.nestedexceptions.NestedExceptionsExample$ChildOfBroken caused by java.lang.ExceptionInInitializerError: Exception java.lang.NoClassDefFoundError: Could not initialize class samples.javacore.nestedexceptions.NestedExceptionsExample$Broken [in thread "main"]
undescribable failure: java.lang.ExceptionInInitializerError caused by samples.javacore.nestedexceptions.NestedExceptionsExample$Undescribable (whose toString threw java.lang.UnsupportedOperationException)
undescribable failure, second use: java.lang.NoClassDefFoundError: Could not initialize class samples.javacore.nestedexceptions.NestedExceptionsExample$BrokenUndescribably caused by java.lang.ExceptionInInitializerError: Exception samples.javacore.nestedexceptions.NestedExceptionsExample$Undescribable [in thread "main"]
prying failure: java.lang.ExceptionInInitializerError caused by prying exception, the worker saw java.lang.NoClassDefFoundError
prying failure, second use: java.lang.NoClassDefFoundError: Could not initialize class samples.javacore.nestedexceptions.NestedExceptionsExample$BrokenPryingly caused by java.lang.ExceptionInInitializerError: Exception samples.javacore.nestedexceptions.NestedExceptionsExample$Prying [in thread "main"]
Class.forName: java.lang.ExceptionInInitializerError caused by java.lang.IllegalArgumentException: broken <clinit> reached by name
reflected method: java.lang.reflect.InvocationTargetException caused by java.lang.IllegalArgumentException: from a reflected method
still running
"#,
    );
}

#[test]
fn should_run_java_code_inside_the_run_of_other_java_code() {
    // The VM runs Java code by itself inside the run of other Java code: a class initializer,
    // a method called by reflection, the method of an access through a var handle. Each such
    // run has its frames on a segment that a run before it left with the thread. The fixture
    // has eight initializers inside one another; calls by reflection twenty runs deep, then
    // none, then three, then twenty again; runs that end with an exception, with the next runs
    // as if they had not been; runs that fail with two monitors, which another thread then
    // takes; a run 500 frames deep among runs of two; accesses through var handles; and four
    // threads with runs of their own. It does the calls by reflection twice: before the
    // program has a lambda, when each is a run of its own, and after.
    assert_success(
        "samples.runtime.runsinsideruns.RunsInsideRunsExample",
        r#"initializers on the stack of the last one: 8
counted back up: 15
counted again: 27
by reflection, by the native
  down 20: 20021
  down 0: 1
  down 3: 3004
  down 20: 20021
  300 calls: 3000000046650
  an array back: 0 1 4 9 16 25
a call that fails: three frames down, fail failThreeDown failThreeDown failThreeDown failThreeDown failures main
  and then down 4: 4005
an initializer that fails: the initializer of Broken
  and then another class: 8
another thread took the monitors after three runs that failed with them: 4
deep and shallow: 2 500 3 40 70 1 500 2
a lambda, and strings joined: 42
by reflection, by method handles
  down 20: 20021
  down 0: 1
  down 3: 3004
  down 20: 20021
  300 calls: 3000000046650
  an array back: 0 1 4 9 16 25
a call that fails: three frames down, fail failThreeDown failThreeDown failThreeDown failThreeDown failures main
  and then down 4: 4005
an initializer that failed before: Could not initialize class samples.runtime.runsinsideruns.RunsInsideRunsExample$Broken
  and then another class: 9
var handles: 1000 swaps, value 499, false, 1500
  a value of the wrong type: WrongMethodTypeException
  and then: 1500
four threads: 99299 199399 299499 399599
"#,
    );
}

#[rstest]
#[case::method_handle_reflection(&[])]
// Each reflective call a native, which runs the method on an interpreter loop of its own, nested
// in the last one: the recursion fills the OS stack, and the VM has to throw before that is full.
#[case::native_reflection(&["-Djdk.reflect.useNativeAccessorOnly=true"])]
fn should_throw_stack_overflow_error_for_runaway_recursion(#[case] jvm_options: &[&str]) {
    // JVMS §2.5.2: a thread that runs out of stack gets a StackOverflowError, here once its frames,
    // charged as HotSpot's interpreter lays them out, fill the stack size `-Xss` or its `Thread`
    // constructor sets. Catchable, with the stack usable again afterwards; a thread that lets it
    // escape dies of it. Calls through method handles and reflection get it too, and so does the
    // initializer of a class first used with the stack full, which leaves the class erroneous.
    // Output matches the reference JVM.
    utils::assert_with_all_args(
        jvm_options,
        "samples.javacore.stackoverflow.StackOverflowExample",
        &[],
        r#"caught java.lang.StackOverflowError, deeper than 1000: true, message: null
fibonacci after the overflow: 6765
worker died of java.lang.StackOverflowError, deeper than 1000: true
depth on a thread asking for a 256 MB stack: 100000
method handle recursion: caught java.lang.StackOverflowError, deeper than 1000: true
reflective recursion: ended in java.lang.StackOverflowError, deeper than 50: true
initializing Lazy with the stack full: java.lang.StackOverflowError
using it later: Could not initialize class samples.javacore.stackoverflow.StackOverflowExample$Lazy
still running
"#,
        "",
        Success,
        0,
        HashMap::default(),
    );
}

/// How deep `StackSizeExample` gets with `args`: through frames with no locals, and with forty.
fn depths_at_overflow(args: &[&str]) -> (i64, i64) {
    let output = get_output_with_raw_args(args);
    let (plain, with_locals) = output
        .trim()
        .split_once(' ')
        .unwrap_or_else(|| panic!("two depths, not {output:?}"));
    (plain.parse().unwrap(), with_locals.parse().unwrap())
}

const STACK_SIZE_EXAMPLE: &str = "samples.javacore.stackoverflow.StackSizeExample";

#[test]
fn should_size_the_thread_stack_by_xss() {
    // `-Xss` sets the stack every thread's frames fill, in bytes. A recursion gets as deep as what
    // startup leaves of it, over the size of its frame: so three quarters of a megabyte more
    // takes it three quarters as much deeper as a megabyte more does, and frames with forty more
    // slots get it a fraction as deep.
    let (quarter, _) = depths_at_overflow(&["-Xss256k", STACK_SIZE_EXAMPLE]);
    let (default, default_with_locals) = depths_at_overflow(&[STACK_SIZE_EXAMPLE]);
    let (double, _) = depths_at_overflow(&["-Xss2m", STACK_SIZE_EXAMPLE]);
    assert!(
        (4 * (default - quarter) - 3 * (double - default)).abs() <= 8,
        "{quarter} {default} {double}"
    );
    assert!(
        default > 3 * default_with_locals,
        "{default} {default_with_locals}"
    );

    // As on HotSpot: zero for the default, which is a megabyte; in hexadecimal as well.
    for option in ["-Xss0", "-Xss0x100000"] {
        assert_eq!(
            depths_at_overflow(&[option, STACK_SIZE_EXAMPLE]),
            (default, default_with_locals),
            "{option}"
        );
    }
}

#[test]
fn should_size_a_thread_stack_as_its_constructor_asks() {
    // A thread that asks for a stack size gets it, as on HotSpot: the same frames take a
    // recursion on it the same number of frames deeper for every byte more.
    let on_thread = |jvm_options: &[&str], stack_size: &str| {
        let args: Vec<&str> = jvm_options
            .iter()
            .copied()
            .chain([STACK_SIZE_EXAMPLE, stack_size])
            .collect();
        depths_at_overflow(&args)
    };
    let (half, _) = on_thread(&[], "524288");
    let one = on_thread(&[], "1048576");
    let two = on_thread(&[], "2097152");
    assert!(
        (2 * (one.0 - half) - (two.0 - one.0)).abs() <= 4,
        "{half} {one:?} {two:?}"
    );

    // One that asks for none gets `-Xss`'s; one that asks for too little, the smallest there is.
    assert_eq!(on_thread(&[], "0"), one);
    assert_eq!(on_thread(&["-Xss2m"], "0"), two);
    assert_eq!(on_thread(&[], "1"), on_thread(&[], "139264"));
}

#[rstest]
#[case::not_a_size("-Xss1x", "Invalid thread stack size: -Xss1x")]
#[case::too_big(
    "-Xss2g",
    "Invalid thread stack size: -Xss2g\nThe specified size exceeds the maximum representable size."
)]
#[case::too_small(
    "-Xss64k",
    "The Java thread stack size specified is too small. Specify at least 136k"
)]
fn should_reject_an_invalid_thread_stack_size(#[case] option: &str, #[case] message: &str) {
    // HotSpot's messages, though its smallest size depends on the platform: 136k is 64-bit Linux's.
    utils::assert_with_all_args(
        &[option],
        STACK_SIZE_EXAMPLE,
        &[],
        "",
        &format!("VM execution failed: Execution Error: {message}\n"),
        utils::ExecutionResult::Failure,
        1,
        HashMap::default(),
    );
}

#[test]
fn should_support_file_dispatcher_for_various_os() {
    let (file_path, _guard) = tmp_file("file_dispatcher_example.txt");
    assert_file_with_args(
        "samples.nio.filedispatcherexample.FileDispatcherExample",
        &[&file_path],
        &file_path,
        "Hello from FileChannel!",
        "Read: Hello from FileChannel!\n",
    );
}

#[test]
fn should_force_and_lock_a_file_channel() {
    // What a file channel does beside reading and writing at its place. It writes at a place
    // that is given, from a buffer of the heap and from a direct one, and its own place stays.
    // It has the system write the file to the device. It locks the whole file and parts of it,
    // shared or not: a part that meets a lock of this VM is refused, by another channel of the
    // same file as well, and a lock goes with its release, its close and the close of its
    // channel. And a stream of the channel tells how much of the file is left to read.
    let (file_path, _guard) = tmp_file("file_channel_force_and_lock.txt");
    assert_success_with_args(
        "samples.nio.filechannelforceandlock.FileChannelForceAndLockExample",
        &[&file_path],
        "written at a place: 5, the channel is at 10 of 12\n\
         forced: 012abc6789XY\n\
         whole: valid true, shared false, from 0, size all\n\
         the other channel: OverlappingFileLockException\n\
         released: valid false\n\
         first: from 2, size 4, shared false, overlaps 0..3 true, overlaps 6..9 false\n\
         second: from 6, size 4, shared true\n\
         a part that meets both: OverlappingFileLockException\n\
         after the release: false false\n\
         last: valid true\n\
         the channel is closed: valid false\n\
         available: 12, after one byte 11, after eight more 3, at the end 0\n\
         the file: 012abc6789XY\n",
    );
}

// On Windows the JDK reads a directory by other natives: this fixture was not run there yet.
#[cfg(unix)]
#[test]
fn should_give_the_entries_of_a_directory() {
    // The entries of a directory as `java.nio.file` gives them: by a directory stream, which
    // leaves out the directory itself and the one above it, with a pattern and with a filter,
    // of a directory with nothing in it, as a stream of paths, and by a walk of the tree below
    // it, whole and one level deep. A stream that is closed gives nothing more. A file and a
    // path with nothing at it are refused with the exception of each. At the end the walk
    // takes the tree away. The fixture sorts what it shows: a system has an order of its own.
    let (directory_path, _guard) = tmp_file("entries");
    assert_success_with_args(
        "samples.nio.directoryentries.DirectoryEntriesExample",
        &[&directory_path],
        "entries: [.hidden, alpha.txt, beta.txt, delta with space.txt, gamma.dat, inner]\n\
         *.txt: [alpha.txt, beta.txt, delta with space.txt]\n\
         directories: [inner]\n\
         empty has an entry: false\n\
         list: 5 files\n\
         walk: [., .hidden, alpha.txt, beta.txt, delta with space.txt, gamma.dat, inner, \
         inner/empty, inner/leaf.txt]\n\
         walk, one level: 7\n\
         closed has an entry: false\n\
         a file: NotDirectoryException alpha.txt\n\
         nothing there: NoSuchFileException missing\n\
         the directory is there: false\n",
    );
}

#[cfg(unix)]
#[test]
fn should_read_and_change_the_attributes_of_files() {
    // The permissions, the owner and the group, the times of a file and of a link itself, the
    // attributes that a program gives a file, the type of the content by the extension, and names
    // with letters that are not ASCII.
    utils::assert_same_as_reference_jvm_in_new_dir(
        "samples.nio.fileattributes.FileAttributesExample",
        |_| {},
    );
}

#[test]
fn should_move_and_copy_files_on_each_system() {
    // `Files.move` and `Files.copy` of files and directories: to a new name, over a file that is
    // there, and why they fail. Also on Windows, which has natives of its own for them
    utils::assert_same_as_reference_jvm(
        &[],
        "samples.javacore.nio.movesandcopies.MovesAndCopiesExample",
        ExecutionResult::Success,
    );
}

#[cfg(unix)]
#[test]
fn should_copy_files() {
    // `Files.copy` of a file, a directory, a link and a stream, with the attributes and without,
    // onto a name that is taken, and of what is not there. The files of an open directory, which
    // gets another name while the program uses it.
    utils::assert_same_as_reference_jvm_in_new_dir("samples.nio.filecopy.FileCopyExample", |_| {});
}

#[cfg(unix)]
#[test]
fn should_move_and_link_files() {
    // `Files.move` gives a file another name: in its directory, in place of a file that is
    // there (refused without the option for it), in one step, and a directory with what is in
    // it. `Files.createLink` gives a file one more name, and the file stays when the first
    // name goes. `Files.createSymbolicLink` makes a link to a file, to a directory and to
    // nothing, and `Files.readSymbolicLink` tells what a link names. What is not there, a
    // name that is taken and a file that is no link have the exception of each.
    let (directory_path, _guard) = tmp_file("moved");
    assert_success_with_args(
        "samples.nio.moveandlinkfiles.MoveAndLinkFilesExample",
        &[&directory_path],
        "moved: false first\n\
         the name is taken: other.txt\n\
         in place of it: false first\n\
         in one step: false fresh\n\
         a directory: false leaf\n\
         nothing to move: missing.txt\n\
         a link: both true false\n\
         the name of the link is taken: twin.txt\n\
         without the first name: both\n\
         a symbolic link: true names twin.txt and reads both\n\
         to a directory: true leaf true\n\
         names nothing: true false gone\n\
         no link: twin.txt\n\
         the link moved: true twin.txt true\n\
         all of it is there: false\n",
    );
}

#[test]
fn should_read_and_write_many_buffers_of_a_file_at_once() {
    // `FileChannel.read` and `write` with an array of buffers: direct ones and ones on the heap,
    // empty ones, more of them than one call of the system takes, and the end of the file
    utils::assert_same_as_reference_jvm(
        &[],
        "samples.javacore.nio.manybuffers.ManyBuffersExample",
        ExecutionResult::Success,
    );
}

#[test]
fn should_send_requests_by_the_http_client() {
    // `java.net.http.HttpClient` and the HTTP server of the JDK in one program: bodies of text,
    // lines and files, a redirection, 10 requests at once, a time limit and no server
    utils::assert_same_as_reference_jvm(
        &[],
        "samples.javacore.net.httpclient.HttpClientExample",
        ExecutionResult::Success,
    );
}

#[test]
fn should_compile_java_by_the_compiler_of_the_jdk() {
    // `javac` through `javax.tools`: a program with sealed interfaces, records, patterns and
    // lambdas, whose class files have the bytes that the reference JVM gives and which then
    // runs, and one with errors
    utils::assert_same_as_reference_jvm(
        &[],
        "samples.javacore.compiler.JavaCompilerExample",
        ExecutionResult::Success,
    );
}

#[test]
fn should_give_each_class_of_the_jdk_the_loader_of_its_module() {
    // The classes of a module of the JDK have one loader, the platform one for `java.sql`,
    // whether the program asked a loader for them or the VM found them as the code named them
    utils::assert_same_as_reference_jvm(
        &[],
        "samples.reflection.loadersofmodules.LoadersOfModulesExample",
        ExecutionResult::Success,
    );
}

#[test]
fn should_connect_by_sockets() {
    // A server and a client of TCP on this machine, each in a thread of its own: by the
    // channels of `java.nio`, with reads and writes of more than one buffer, options and the
    // end of one side; by the sockets of `java.net`, with a port that is taken and with limits
    // of time that run out; and by channels that do not wait. A port where nobody listens
    // refuses each of them.
    if cfg!(windows) {
        // the messages of the system differ there
        return utils::assert_same_as_reference_jvm(
            &[],
            "samples.net.sockets.SocketsExample",
            ExecutionResult::Success,
        );
    }
    assert_success(
        "samples.net.sockets.SocketsExample",
        "a server channel listens on 127.0.0.1, on a port of its own: true, reuses its address: true\n\
         the server has a connection from 127.0.0.1, on its port: true, from another port: true\n\
         options: no delay true, keep alive true, linger -1 then 5, a receive buffer of 16 K or more: true\n\
         the server read: ping\n\
         the server wrote 5 bytes, and then read: -1\n\
         the client was connected: true, to the port of the server: true\n\
         the client read 5 bytes: PI and NG!\n\
         the port is taken: Address already in use\n\
         nobody came: Accept timed out\n\
         a socket from 127.0.0.1 to 127.0.0.1, connected: true\n\
         the server read 'h', and 5 more are there: ello\n\
         nothing more: Read timed out\n\
         the end: -1\n\
         the client read: bye\n\
         no connection yet: true\n\
         connected with no wait: true, nothing to read: 0\n\
         then: x\n\
         a socket: ConnectException, Connection refused\n\
         a channel: ConnectException, Connection refused\n\
         a channel that does not wait: ConnectException, true\n",
    );
}

#[test]
fn should_wait_for_many_channels_with_a_selector() {
    // What a selector tells of the two ends of a pipe: ready to write, ready to read, closed,
    // and nothing after its key is cancelled. A selector that waits comes back when it is
    // woken, when its thread is interrupted and when it is closed. A connect that a selector
    // waits for, and a server that has five clients in one thread.
    if cfg!(windows) {
        // the messages of the system differ there
        return utils::assert_same_as_reference_jvm(
            &[],
            "samples.net.selectors.SelectorsExample",
            ExecutionResult::Success,
        );
    }
    assert_success(
        "samples.net.selectors.SelectorsExample",
        "a pipe: 2 keys, ready 1, to write: true, to read: false\n\
         nothing in 20 ms: 0\n\
         written: 1 ready, the source: true\n\
         read 3 bytes, then ready: 0\n\
         the other end closed: 1 ready, read -1, keys: 1\n\
         cancelled: valid false, keys: 0\n\
         a cancelled key: CancelledKeyException\n\
         woken before: 0\n\
         woken by another thread: 0\n\
         interrupted: 0 true\n\
         ready: 0\n\
         open: false\n\
         a connect that a selector waits for: true\n\
         connections: 5\n\
         client 0: HELLO FROM CLIENT 0\n\
         client 1: HELLO FROM CLIENT 1\n\
         client 2: HELLO FROM CLIENT 2\n\
         client 3: HELLO FROM CLIENT 3\n\
         client 4: HELLO FROM CLIENT 4\n",
    );
}

#[test]
fn should_support_exceptions() {
    let expected_error_text = if cfg!(windows) {
        "non_existing\\non_existing.txt (The system cannot find the path specified. (os error 3))"
    } else {
        "non_existing/non_existing.txt (No such file or directory (os error 2))"
    };
    assert_success(
        "samples.javacore.exceptionexample.ExceptionExample",
        r#"Running case: FewTriesInOneMethod
Inside try block
Caught as Throwable: java.lang.Error: This is an error. cause=null stackTrace=[samples.javacore.exceptionexample.FewTriesInOneMethod.thrower(ExceptionExample.java:72), samples.javacore.exceptionexample.FewTriesInOneMethod.runImpl(ExceptionExample.java:54), samples.javacore.exceptionexample.Case.run(ExceptionExample.java:32), samples.javacore.exceptionexample.ExceptionExample.main(ExceptionExample.java:21)] suppressed=[]
Inside another try block
Caught as Throwable second time: java.lang.IndexOutOfBoundsException: This is an index out of bounds exception. cause=null stackTrace=[samples.javacore.exceptionexample.FewTriesInOneMethod.runImpl(ExceptionExample.java:65), samples.javacore.exceptionexample.Case.run(ExceptionExample.java:32), samples.javacore.exceptionexample.ExceptionExample.main(ExceptionExample.java:21)] suppressed=[]

Running case: TryWithResources
Inside try-with-resources block
Doing something with the resource
Custom resource is about to be closed
Custom resource is closed
Caught try-with-resources exception: java.lang.RuntimeException: An error occurred while using the resource. cause=null stackTrace=[samples.javacore.exceptionexample.CustomResource.doSomethingAndThrow(ExceptionExample.java:247), samples.javacore.exceptionexample.TryWithResources.tryWithResourcesWithNoCatch(ExceptionExample.java:95), samples.javacore.exceptionexample.TryWithResources.runImpl(ExceptionExample.java:87), samples.javacore.exceptionexample.Case.run(ExceptionExample.java:32), samples.javacore.exceptionexample.ExceptionExample.main(ExceptionExample.java:21)] suppressed=[]

Running case: TryWithResources
Inside try-with-resources block
Doing something with the resource
Custom resource is about to be closed
Caught try-with-resources exception: java.lang.RuntimeException: An error occurred while using the resource. cause=null stackTrace=[samples.javacore.exceptionexample.CustomResource.doSomethingAndThrow(ExceptionExample.java:247), samples.javacore.exceptionexample.TryWithResources.tryWithResourcesWithNoCatch(ExceptionExample.java:95), samples.javacore.exceptionexample.TryWithResources.runImpl(ExceptionExample.java:87), samples.javacore.exceptionexample.Case.run(ExceptionExample.java:32), samples.javacore.exceptionexample.ExceptionExample.main(ExceptionExample.java:21)] suppressed=[java.lang.IllegalStateException: An error occurred while closing the resource]

Running case: TryWithResourcesMimic
Inside try-with-resources block
Doing something with the resource
Custom resource is about to be closed
Custom resource is closed
Caught try-with-resources exception: java.lang.RuntimeException: An error occurred while using the resource. cause=null stackTrace=[samples.javacore.exceptionexample.CustomResource.doSomethingAndThrow(ExceptionExample.java:247), samples.javacore.exceptionexample.TryWithResourcesMimic.tryWithResourcesMimic(ExceptionExample.java:121), samples.javacore.exceptionexample.TryWithResourcesMimic.runImpl(ExceptionExample.java:111), samples.javacore.exceptionexample.Case.run(ExceptionExample.java:32), samples.javacore.exceptionexample.ExceptionExample.main(ExceptionExample.java:21)] suppressed=[]

Running case: TryWithResourcesMimic
Inside try-with-resources block
Doing something with the resource
Custom resource is about to be closed
Caught try-with-resources exception: java.lang.RuntimeException: An error occurred while using the resource. cause=null stackTrace=[samples.javacore.exceptionexample.CustomResource.doSomethingAndThrow(ExceptionExample.java:247), samples.javacore.exceptionexample.TryWithResourcesMimic.tryWithResourcesMimic(ExceptionExample.java:121), samples.javacore.exceptionexample.TryWithResourcesMimic.runImpl(ExceptionExample.java:111), samples.javacore.exceptionexample.Case.run(ExceptionExample.java:32), samples.javacore.exceptionexample.ExceptionExample.main(ExceptionExample.java:21)] suppressed=[java.lang.IllegalStateException: An error occurred while closing the resource]

Running case: ReThrowWithCause
Inside try block
Caught as Throwable: java.lang.RuntimeException: This is a runtime exception. cause=null stackTrace=[samples.javacore.exceptionexample.ReThrowWithCause.runImpl(ExceptionExample.java:142), samples.javacore.exceptionexample.Case.run(ExceptionExample.java:32), samples.javacore.exceptionexample.ExceptionExample.main(ExceptionExample.java:21)] suppressed=[]
Caught as IllegalStateException: java.lang.IllegalStateException: java.lang.RuntimeException: This is a runtime exception. cause=java.lang.RuntimeException: This is a runtime exception stackTrace=[samples.javacore.exceptionexample.ReThrowWithCause.runImpl(ExceptionExample.java:145), samples.javacore.exceptionexample.Case.run(ExceptionExample.java:32), samples.javacore.exceptionexample.ExceptionExample.main(ExceptionExample.java:21)] suppressed=[]

Running case: FinallyIllustration
Executing try block
Executing finally block
No exception in try, finally still executes: try-finally
============================
Executing try block
Executing catch blockjava.lang.RuntimeException: Exception in try
Executing finally block
Caught exception in try, finally still executes: try-catch-finally
============================
Executing try block
Executing finally block
Caught as Throwable: java.lang.RuntimeException: Exception in try. cause=null stackTrace=[samples.javacore.exceptionexample.FinallyIllustration.withUncaughtException(ExceptionExample.java:208), samples.javacore.exceptionexample.FinallyIllustration.runImpl(ExceptionExample.java:167), samples.javacore.exceptionexample.Case.run(ExceptionExample.java:32), samples.javacore.exceptionexample.ExceptionExample.main(ExceptionExample.java:21)] suppressed=[]
Uncaught exception in try, finally still executes: try-finally

Running case: ExceptionFromNativeMethod
Caught as IOException: java.io.FileNotFoundException: {ERROR_TEXT}. cause=null stackTrace=[java.base/java.io.FileOutputStream.open0(Native Method), java.base/java.io.FileOutputStream.open(FileOutputStream.java:255), java.base/java.io.FileOutputStream.<init>(FileOutputStream.java:210), java.base/java.io.FileOutputStream.<init>(FileOutputStream.java:120), java.base/java.io.FileWriter.<init>(FileWriter.java:67), samples.javacore.exceptionexample.ExceptionFromNativeMethod.open(ExceptionExample.java:231), samples.javacore.exceptionexample.ExceptionFromNativeMethod.runImpl(ExceptionExample.java:224), samples.javacore.exceptionexample.Case.run(ExceptionExample.java:32), samples.javacore.exceptionexample.ExceptionExample.main(ExceptionExample.java:21)] suppressed=[]

"#.replace("{ERROR_TEXT}", expected_error_text).as_str(),
    );
}

#[test]
fn should_support_both_stdout_and_stderr() {
    assert_success_with_stderr(
        "samples.system.normaloutputwitherroutput.NormalOutputWithErrorOutput",
        r#"This is normal output.
This is another normal output.
"#,
        r#"This is error output.
This is another error output.
"#,
    );
}

#[test]
fn should_start_trace_at_call_site_when_fill_in_stack_trace_called_explicitly() {
    // Regression: calling `Throwable.fillInStackTrace()` directly on an already-constructed
    // throwable must produce a trace starting at the call site, not at the synthetic native
    // `fillInStackTrace` frames (there is no `<init>` frame on the stack to skip past).
    assert_success(
        "samples.exceptions.proper.handling.of.fillinstacktrace.FillInStackTraceExplicit",
        "[samples.exceptions.proper.handling.of.fillinstacktrace.FillInStackTraceExplicit.refill(FillInStackTraceExplicit.java:13), samples.exceptions.proper.handling.of.fillinstacktrace.FillInStackTraceExplicit.main(FillInStackTraceExplicit.java:8)]\n",
    );
}

#[test]
fn should_start_a_stack_trace_past_the_frames_that_fill_it_in() {
    // As HotSpot walks the stack down from the top, skipping `fillInStackTrace` (an override as
    // well) and the throwable's own constructors, and keeping everything below: a method of the
    // throwable's class that made it, or the constructor of another throwable. Output matches the
    // reference JVM.
    assert_success(
        "samples.exceptions.proper.handling.of.fillinstacktrace.StackTraceStartExample",
        r#"made by a method of its own class: create:11, then main:54
with fillInStackTrace overridden: refilling:42, then main:55
through chained constructors: chained:46, then main:56
made by another's constructor: <init>:32, then inner:50
"#,
    );
}

#[test]
fn should_tell_the_module_and_the_loader_of_a_stack_trace_element() {
    // A stack trace element tells the module of the class of its frame, the version of the
    // module and the name of the class loader: none and "app" for a class of the program, and
    // for a class of the JDK its module with the version of the JDK. So a line of a printed
    // stack trace starts with the module of a class of the JDK, as in `at
    // java.base/java.lang.String.substring`. Shown for frames of the program, of java.base and
    // of java.logging, for an exception of the JDK and of the VM, and for the stack of a
    // thread, of its own and of another one. Output matches the reference JVM.
    assert_success(
        "samples.exceptions.stacktrace.modules.StackTraceModulesExample",
        r#"in the program
  samples.exceptions.stacktrace.modules.StackTraceModulesExample.main(StackTraceModulesExample.java) | module null | version none | loader app
under java.base
  samples.exceptions.stacktrace.modules.StackTraceModulesExample$1.compare(StackTraceModulesExample.java) | module null | version none | loader app
  samples.exceptions.stacktrace.modules.StackTraceModulesExample$1.compare(StackTraceModulesExample.java) | module null | version none | loader app
  java.base/java.util.TreeMap.compare(TreeMap.java) | module java.base | version that of the JDK | loader null
  java.base/java.util.TreeMap.addEntryToEmptyMap(TreeMap.java) | module java.base | version that of the JDK | loader null
  java.base/java.util.TreeMap.put(TreeMap.java) | module java.base | version that of the JDK | loader null
under java.logging
  samples.exceptions.stacktrace.modules.StackTraceModulesExample$2.publish(StackTraceModulesExample.java) | module null | version none | loader app
  java.logging/java.util.logging.Logger.log(Logger.java) | module java.logging | version that of the JDK | loader null
  java.logging/java.util.logging.Logger.doLog(Logger.java) | module java.logging | version that of the JDK | loader null
  java.logging/java.util.logging.Logger.log(Logger.java) | module java.logging | version that of the JDK | loader null
  java.logging/java.util.logging.Logger.info(Logger.java) | module java.logging | version that of the JDK | loader null
  samples.exceptions.stacktrace.modules.StackTraceModulesExample.main(StackTraceModulesExample.java) | module null | version none | loader app
java.lang.StringIndexOutOfBoundsException: Range [2, 1) out of bounds for length 3
	at java.base/jdk.internal.util.Preconditions$1.apply(Preconditions.java)
	at java.base/jdk.internal.util.Preconditions$1.apply(Preconditions.java)
	at java.base/jdk.internal.util.Preconditions$4.apply(Preconditions.java)
	at java.base/jdk.internal.util.Preconditions$4.apply(Preconditions.java)
	at java.base/jdk.internal.util.Preconditions.outOfBounds(Preconditions.java)
	at java.base/jdk.internal.util.Preconditions.outOfBoundsCheckFromToIndex(Preconditions.java)
	at java.base/jdk.internal.util.Preconditions.checkFromToIndex(Preconditions.java)
	at java.base/java.lang.String.checkBoundsBeginEnd(String.java)
	at java.base/java.lang.String.substring(String.java)
	at samples.exceptions.stacktrace.modules.StackTraceModulesExample.deeper(StackTraceModulesExample.java)
	at samples.exceptions.stacktrace.modules.StackTraceModulesExample.deeper(StackTraceModulesExample.java)
	at samples.exceptions.stacktrace.modules.StackTraceModulesExample.deeper(StackTraceModulesExample.java)
	at samples.exceptions.stacktrace.modules.StackTraceModulesExample.main(StackTraceModulesExample.java)
its first and last frames
  java.base/jdk.internal.util.Preconditions$1.apply(Preconditions.java) | module java.base | version that of the JDK | loader null
  samples.exceptions.stacktrace.modules.StackTraceModulesExample.main(StackTraceModulesExample.java) | module null | version none | loader app
a cast
  samples.exceptions.stacktrace.modules.StackTraceModulesExample.main(StackTraceModulesExample.java) | module null | version none | loader app
an index
  samples.exceptions.stacktrace.modules.StackTraceModulesExample.main(StackTraceModulesExample.java) | module null | version none | loader app
of this thread
  java.base/java.lang.Thread.getStackTrace(Thread.java) | module java.base | version that of the JDK | loader null
  samples.exceptions.stacktrace.modules.StackTraceModulesExample.main(StackTraceModulesExample.java) | module null | version none | loader app
of a thread that runs: in Thread of java.base true, in the program true
app/my.module@1.0/p.Type.run(Type.java:7)
p.Type.run(Native Method)
"#,
    );
}

#[test]
fn should_leave_hidden_frames_out_of_a_stack_trace() {
    // A stack trace has no frame of a class that the JDK makes while a program runs, for a
    // lambda or for a method handle, and none of a method of the JDK that is marked as
    // hidden: it shows the body of a lambda right below the method that called it, and a
    // method called by a handle right below its caller. The stack of a thread has the same
    // frames. Such a class is of the module of the class it is made for. The JDK goes by
    // both itself: when a method called by reflection is given a wrong argument, it reads the
    // stack trace of the failed conversion to tell a refused argument from a failure of the
    // method, and throws an IllegalArgumentException. Output matches the reference JVM.
    assert_success(
        "samples.exceptions.stacktrace.hidden.HiddenFramesExample",
        r#"in a lambda: HiddenFramesExample.where < HiddenFramesExample.lambda$main$0 < HiddenFramesExample.main
by a method reference: HiddenFramesExample.where < HiddenFramesExample.here < HiddenFramesExample.main
in a lambda in a lambda: HiddenFramesExample.where < HiddenFramesExample.lambda$main$2 < HiddenFramesExample.lambda$main$1 < HiddenFramesExample.main
in a lambda that the JDK calls: HiddenFramesExample.where < HiddenFramesExample.lambda$main$3 < ImmutableCollections$List12.forEach < HiddenFramesExample.main
by a handle, exactly: HiddenFramesExample.where < HiddenFramesExample.here < HiddenFramesExample.main
by a handle, converted: HiddenFramesExample.where < HiddenFramesExample.here < HiddenFramesExample.main
by a bound handle: HiddenFramesExample.where < HiddenFramesExample.onObject < HiddenFramesExample.main
by a handle with an argument dropped: HiddenFramesExample.where < HiddenFramesExample.here < HiddenFramesExample.main
by reflection: HiddenFramesExample.where < HiddenFramesExample.here < DirectMethodHandleAccessor.invoke < Method.invoke < HiddenFramesExample.main
in a thread: HiddenFramesExample.where < HiddenFramesExample.lambda$main$4 < Thread.run
frames of a thread and of a throwable, in a lambda ten calls in: 14 13
the class of a lambda of the program is in its module: true
the class of a lambda of the JDK is in: java.base
an int for an int, a short for an int: 42 42
a long, a String and nothing for an int: IllegalArgumentException (argument type mismatch), IllegalArgumentException (argument type mismatch), IllegalArgumentException
an Integer for a String: IllegalArgumentException (argument type mismatch)
a constructor with an int, a long and a String: 5, IllegalArgumentException (argument type mismatch), IllegalArgumentException (argument type mismatch)
of three hundred calls, refused: 100
"#,
    );
}

#[test]
fn should_print_info_about_unhandled_exception() {
    const ENTRY: &str = "samples.javacore.unhandledexception.UnhandledExceptionExample";
    // `String`'s line numbers differ between JDK releases, so take them from the reference JVM's
    // trace (which can't be compared as a whole: ours ends with an empty line)
    let reference_stderr = utils::run_reference_jvm(&[], ENTRY).stderr;
    let string_line = |method: &str| {
        Regex::new(&format!(
            r"java\.lang\.String\.{method}\(String\.java:(\d+)\)"
        ))
        .unwrap()
        .captures(&reference_stderr)
        .unwrap_or_else(|| panic!("No String.{method} frame in: {reference_stderr}"))[1]
            .to_string()
    };
    let check_bounds_line = string_line("checkBoundsBeginEnd");
    let substring_line = string_line("substring");
    utils::assert_failure_with_stderr(
        ENTRY,
        r#""#,
        &format!(
            r#"Exception in thread "main" java.lang.StringIndexOutOfBoundsException: Range [2, 1) out of bounds for length 5
	at java.base/jdk.internal.util.Preconditions$1.apply(Preconditions.java:55)
	at java.base/jdk.internal.util.Preconditions$1.apply(Preconditions.java:52)
	at java.base/jdk.internal.util.Preconditions$4.apply(Preconditions.java:213)
	at java.base/jdk.internal.util.Preconditions$4.apply(Preconditions.java:210)
	at java.base/jdk.internal.util.Preconditions.outOfBounds(Preconditions.java:98)
	at java.base/jdk.internal.util.Preconditions.outOfBoundsCheckFromToIndex(Preconditions.java:112)
	at java.base/jdk.internal.util.Preconditions.checkFromToIndex(Preconditions.java:349)
	at java.base/java.lang.String.checkBoundsBeginEnd(String.java:{check_bounds_line})
	at java.base/java.lang.String.substring(String.java:{substring_line})
	at samples.javacore.unhandledexception.UnhandledExceptionExample.fun3(UnhandledExceptionExample.java:18)
	at samples.javacore.unhandledexception.UnhandledExceptionExample.fun2(UnhandledExceptionExample.java:13)
	at samples.javacore.unhandledexception.UnhandledExceptionExample.fun1(UnhandledExceptionExample.java:9)
	at samples.javacore.unhandledexception.UnhandledExceptionExample.main(UnhandledExceptionExample.java:5)
"#
        ),
    );
}

#[test]
fn should_support_scoped_values() {
    assert_success(
        "samples.concurrency.scopedvalue.ScopedValueExample",
        r#"bound outside: false
user: alice
user: alice
user: alice
nested: bob level 2
restored: alice, level bound: false
call result: CAROL
orElse outside: nobody
unbound get: NoSuchElementException
bound in new thread: false
"#,
    );
}

#[test]
fn should_spawn_and_run_a_thread() {
    // main starts a non-daemon worker and returns without joining; the VM must wait for the worker
    // before exiting, so its output is deterministic. The worker prints its own thread name, which
    // proves Thread.currentThread() reports per-thread identity rather than the main thread.
    assert_success(
        "samples.concurrency.threads.ThreadStartDemo",
        "running in: worker\n",
    );
}

#[test]
fn should_report_uncaught_exception_against_the_spawning_thread() {
    // A spawned thread whose run() throws: the uncaught exception is dispatched against that
    // thread's own name ("worker"), not "main", and main still exits normally (code 0). This
    // exercises per-thread uncaught-exception dispatch and virtual run() resolution (run() is an
    // override on a Thread subclass).
    utils::assert_success_with_stderr(
        "samples.concurrency.threads.WorkerUncaughtDemo",
        "",
        r#"Exception in thread "worker" java.lang.RuntimeException: boom from worker
	at samples.concurrency.threads.WorkerUncaughtDemo$1.run(WorkerUncaughtDemo.java:12)
"#,
    );
}

#[test]
fn should_join_a_thread() {
    // join() blocks main until the worker terminates, so the two lines are strictly ordered.
    // Exercises Thread.join -> synchronized(thread) + Object.wait, woken by the VM at thread death.
    assert_success(
        "samples.concurrency.threads.JoinDemo",
        "worker done\nmain after join\n",
    );
}

#[test]
fn should_serialize_shared_state_with_synchronized() {
    // Two (unnamed) threads each do 100_000 `synchronized(lock) { counter++; }`, joined by main.
    // The result is exactly 200000 only if the monitor provides real mutual exclusion.
    assert_success("samples.concurrency.threads.SyncCounterDemo", "200000\n");
}

#[test]
fn should_lock_in_synchronized_methods() {
    // `synchronized` methods (ACC_SYNCHRONIZED) hold their receiver's monitor, or the class's for
    // a static method: observable through `holdsLock` inside and after the call, reentrant, let go
    // when an exception leaves the method and when the thread dies of a failed class
    // initialization inside it, exclusive between four threads, and enough for `wait`.
    assert_success(
        "samples.concurrency.threads.SynchronizedMethodsExample",
        r#"held inside instance method: true
held inside static method: true
held after return: false false
reentrant: true true true
released after exception: true
worker died: true
entered after worker died: true
counters: 100000 100000
taken: 42
"#,
    );
}

#[test]
fn should_coordinate_with_wait_notify() {
    // Classic monitor handshake: main waits on `lock` until the producer sets a flag and notifies.
    assert_success(
        "samples.concurrency.threads.WaitNotifyDemo",
        "consumed: true\n",
    );
}

#[test]
fn should_wake_all_waiters_with_notify_all() {
    // Three workers block in lock.wait(); a single lock.notifyAll() must release every one of them
    // (were it to wake only one, the two remaining join()s would hang forever). All three then
    // increment a shared counter under the lock, so the total is exactly 3.
    assert_success("samples.concurrency.threads.NotifyAllDemo", "awoken: 3\n");
}

#[test]
fn should_sleep_for_the_requested_duration() {
    // Thread.sleep(200) must actually block ~200ms (sleepNanos0), not return immediately.
    assert_success("samples.concurrency.threads.SleepDemo", "slept\n");
}

#[test]
fn should_interrupt_a_sleeping_thread() {
    // interrupt() while the worker is in Thread.sleep wakes it with InterruptedException.
    assert_success(
        "samples.concurrency.threads.InterruptSleepDemo",
        "sleep interrupted\n",
    );
}

#[test]
fn should_interrupt_a_waiting_thread() {
    // interrupt() while the worker is in Object.wait wakes it with InterruptedException.
    assert_success(
        "samples.concurrency.threads.InterruptWaitDemo",
        "wait interrupted\n",
    );
}

#[test]
fn should_report_thread_state_transitions() {
    // getState() reflects the real lifecycle: NEW before start, WAITING while parked in Object.wait,
    // TERMINATED after the thread finishes (backed by Thread$FieldHolder.threadStatus).
    assert_success(
        "samples.concurrency.threads.ThreadStateDemo",
        "NEW\nWAITING\nTERMINATED\n",
    );
}

#[test]
fn should_isolate_thread_local_state() {
    // ThreadLocal is per-thread: a worker's value doesn't leak into main, both differ from the
    // initial value, and remove() restores the initial. Exercises Reference.refersTo0 (how
    // ThreadLocalMap matches keys) and clear0 (remove).
    assert_success(
        "samples.concurrency.threads.ThreadLocalDemo",
        "main-set=100\nmain-after-worker=100\nmain-after-remove=0\n",
    );
}

#[test]
fn should_capture_current_thread_stack_trace() {
    // Thread.currentThread().getStackTrace() walks this thread's live frame chain, innermost first.
    assert_success(
        "samples.concurrency.threads.CurrentStackTraceDemo",
        "java.lang.Thread.getStackTrace\n\
         samples.concurrency.threads.CurrentStackTraceDemo.level2\n\
         samples.concurrency.threads.CurrentStackTraceDemo.level1\n\
         samples.concurrency.threads.CurrentStackTraceDemo.main\n",
    );
}

#[test]
fn should_stop_the_world_under_running_and_blocked_threads() {
    // System.gc() stops the world: every thread that runs Java stops at a safepoint. Threads that
    // keep running get there by themselves, and go on with their work intact. Threads that are
    // blocked never get there, in a read of the standard input, which stays open and silent here,
    // in sleep, wait and park, waiting for a monitor or for a class another thread is initializing,
    // and count as stopped where they are. A VM that waited for any of them would never finish.
    // Output matches the reference JVM.
    let output = utils::get_output_with_idle_stdin(
        &["samples.concurrency.threads.StopTheWorldExample"],
        utils::patience(),
    );
    assert_eq!(
        output,
        "stopped the world 50 times while 4 threads ran, and their sums are whole: [true, true, true, true]\n\
         stopped the world five times with threads blocked in read, sleep, wait and park, on a monitor and on a class being initialized: true\n\
         and they went on afterwards: [interrupted, notified, unparked, entered, initialized 42, used 42]\n"
    );
}

#[test]
fn should_capture_another_thread_stack_trace_via_safepoint() {
    // main dumps a *running* worker's stack with worker.getStackTrace(). This stops the world, the
    // worker at a cooperative safepoint (the interpreter polls each iteration), where it puts the
    // places of its frames on file; main then sees the method the worker is looping in.
    assert_success(
        "samples.concurrency.threads.ThreadDumpDemo",
        "top=samples.concurrency.threads.ThreadDumpDemo$Spinner.spin\n",
    );
}

#[test]
fn should_show_the_state_and_the_stack_of_a_waiting_thread() {
    // Another thread sees where a thread waits, in park, wait, sleep and join and on a monitor, with
    // and without a time, and that it is WAITING, TIMED_WAITING or BLOCKED there. A thread that was
    // unparked is RUNNABLE again, and one that is not up has no stack.
    utils::assert_same_as_reference_jvm(
        &[],
        "samples.concurrency.threads.WaitingThreadStacksExample",
        ExecutionResult::Success,
    );
}

#[rstest]
#[case::main_returns(&[])]
#[case::main_throws(&["throws"])]
#[case::main_throws_and_nothing_handles_it(&["throws unhandled"])]
fn should_end_the_main_thread_when_main_ends(#[case] args: &[&str]) {
    // The main thread is alive and can be joined like any other. It ends with `main`, and tells of
    // the exception that ended it, while other threads go on; the shutdown hooks run after them.
    utils::assert_same_as_reference_jvm_with_args(
        "samples.concurrency.threads.MainThreadEndExample",
        args,
    );
}

#[test]
fn should_handle_advanced_thread_edge_cases() {
    // One orchestrated program stressing the tricky corners of the whole threading milestone, each
    // scenario deterministic and bounded (throws on regression instead of hanging):
    //   1. Object.wait from nested (reentrant) synchronized releases ALL levels and restores depth
    //   2. interrupt status: isInterrupted() non-clearing, static interrupted() clearing, an
    //      interrupt preset before wait() throws immediately and clears the flag
    //   3. timed wait returns on timeout with no notifier
    //   4. a thread contending for a held monitor reports Thread.State.BLOCKED
    //   5. starting an already-run thread throws IllegalThreadStateException (threadStatus set)
    //   6. AtomicInteger incremented by many threads loses no updates (atomic Unsafe CAS)
    assert_success(
        "samples.concurrency.threads.ThreadEdgeCasesDemo",
        "1 reentrant-wait ok\n2 interrupt-semantics ok\n3 timed-wait ok\n4 blocked-state ok\n5 double-start ok\n6 atomic-cas ok\nall edge cases passed\n",
    );
}

#[rstest]
#[case::alone(&["--help"])]
#[case::after_other_options(&["-Dsome.property=value", "-Xmx64m", "--help"])]
#[case::by_its_short_name_after_another_option(&["-Xmx64m", "-h"])]
fn should_print_help_message(#[case] options: &[&str]) {
    // wherever it is among the options before the main class, as `java` has it
    let expected_stdout = r#"Usage: rusty-jvm [options] <mainclass> [args...]

Options:
    -D<name>=<value>  Set a system property
    -X<option>        JVM options
    -XX:<option>      Advanced JVM options
    --<option>        Java launcher options
    -<option>         Java standard options
    -h, --help        Show this help message
    -V, --version     Show version information
"#;
    utils::assert_with_all_args(
        options,
        "",
        &[],
        expected_stdout,
        "",
        ExecutionResult::Success,
        0,
        HashMap::default(),
    );
}

#[rstest]
#[case::alone(&["--version"])]
#[case::after_other_options(&["-Dsome.property=value", "-Xmx64m", "--version"])]
#[case::by_its_short_name_after_another_option(&["-Xmx64m", "-V"])]
fn should_print_version_message(#[case] options: &[&str]) {
    // wherever it is among the options before the main class, as `java` has it
    let expected_stdout = "rusty-jvm 0.7.0\n";
    utils::assert_with_all_args(
        options,
        "",
        &[],
        expected_stdout,
        "",
        ExecutionResult::Success,
        0,
        HashMap::default(),
    );
}

#[test]
fn should_support_getting_declared_fields() {
    assert_success(
        "samples.reflection.trivial.declaredfields.DeclaredFieldsExample",
        r#"Class: samples.reflection.trivial.declaredfields.Examinee
All declared fields:
Information about field: publicField
------------------------------------------------
String representation: public int samples.reflection.trivial.declaredfields.Examinee.publicField
Generic String representation: public int samples.reflection.trivial.declaredfields.Examinee.publicField
Class: class samples.reflection.trivial.declaredfields.Examinee
Modifiers: public
Type: int
Generic Parameter Type: int
Is Synthetic: false
Annotations: 

Information about field: publicStaticField
------------------------------------------------
String representation: public static java.lang.Object samples.reflection.trivial.declaredfields.Examinee.publicStaticField
Generic String representation: public static java.lang.Object samples.reflection.trivial.declaredfields.Examinee.publicStaticField
Class: class samples.reflection.trivial.declaredfields.Examinee
Modifiers: public static
Type: class java.lang.Object
Generic Parameter Type: java.lang.Object
Is Synthetic: false
Annotations: 

Information about field: protectedField
------------------------------------------------
String representation: protected java.lang.String samples.reflection.trivial.declaredfields.Examinee.protectedField
Generic String representation: protected java.lang.String samples.reflection.trivial.declaredfields.Examinee.protectedField
Class: class samples.reflection.trivial.declaredfields.Examinee
Modifiers: protected
Type: class java.lang.String
Generic Parameter Type: java.lang.String
Is Synthetic: false
Annotations: 

Information about field: privateField
------------------------------------------------
String representation: private double samples.reflection.trivial.declaredfields.Examinee.privateField
Generic String representation: private double samples.reflection.trivial.declaredfields.Examinee.privateField
Class: class samples.reflection.trivial.declaredfields.Examinee
Modifiers: private
Type: double
Generic Parameter Type: double
Is Synthetic: false
Annotations: 
 - @java.lang.Deprecated(forRemoval=false, since="")

Information about field: packagePrivateFinalField
------------------------------------------------
String representation: final int[] samples.reflection.trivial.declaredfields.Examinee.packagePrivateFinalField
Generic String representation: final int[] samples.reflection.trivial.declaredfields.Examinee.packagePrivateFinalField
Class: class samples.reflection.trivial.declaredfields.Examinee
Modifiers: final
Type: class [I
Generic Parameter Type: int[]
Is Synthetic: false
Annotations: 

Information about field: staticFinalField
------------------------------------------------
String representation: static final java.lang.String samples.reflection.trivial.declaredfields.Examinee.staticFinalField
Generic String representation: static final java.lang.String samples.reflection.trivial.declaredfields.Examinee.staticFinalField
Class: class samples.reflection.trivial.declaredfields.Examinee
Modifiers: static final
Type: class java.lang.String
Generic Parameter Type: java.lang.String
Is Synthetic: false
Annotations: 

Information about field: staticNonFinalField
------------------------------------------------
String representation: static java.util.Map samples.reflection.trivial.declaredfields.Examinee.staticNonFinalField
Generic String representation: static java.util.Map<java.lang.String, java.lang.Integer> samples.reflection.trivial.declaredfields.Examinee.staticNonFinalField
Class: class samples.reflection.trivial.declaredfields.Examinee
Modifiers: static
Type: interface java.util.Map
Generic Parameter Type: java.util.Map<java.lang.String, java.lang.Integer>
Is Synthetic: false
Annotations: 

Information about field: transientField
------------------------------------------------
String representation: transient java.lang.String samples.reflection.trivial.declaredfields.Examinee.transientField
Generic String representation: transient java.lang.String samples.reflection.trivial.declaredfields.Examinee.transientField
Class: class samples.reflection.trivial.declaredfields.Examinee
Modifiers: transient
Type: class java.lang.String
Generic Parameter Type: java.lang.String
Is Synthetic: false
Annotations: 

Public only fields:
Information about field: publicField
------------------------------------------------
String representation: public int samples.reflection.trivial.declaredfields.Examinee.publicField
Generic String representation: public int samples.reflection.trivial.declaredfields.Examinee.publicField
Class: class samples.reflection.trivial.declaredfields.Examinee
Modifiers: public
Type: int
Generic Parameter Type: int
Is Synthetic: false
Annotations: 

Information about field: publicStaticField
------------------------------------------------
String representation: public static java.lang.Object samples.reflection.trivial.declaredfields.Examinee.publicStaticField
Generic String representation: public static java.lang.Object samples.reflection.trivial.declaredfields.Examinee.publicStaticField
Class: class samples.reflection.trivial.declaredfields.Examinee
Modifiers: public static
Type: class java.lang.Object
Generic Parameter Type: java.lang.Object
Is Synthetic: false
Annotations: 

Class: samples.reflection.trivial.declaredfields.Examinee$MyInner
All declared fields:
Information about field: i
------------------------------------------------
String representation: int samples.reflection.trivial.declaredfields.Examinee$MyInner.i
Generic String representation: int samples.reflection.trivial.declaredfields.Examinee$MyInner.i
Class: class samples.reflection.trivial.declaredfields.Examinee$MyInner
Modifiers: 
Type: int
Generic Parameter Type: int
Is Synthetic: false
Annotations: 

Information about field: this$0
------------------------------------------------
String representation: final samples.reflection.trivial.declaredfields.Examinee samples.reflection.trivial.declaredfields.Examinee$MyInner.this$0
Generic String representation: final samples.reflection.trivial.declaredfields.Examinee samples.reflection.trivial.declaredfields.Examinee$MyInner.this$0
Class: class samples.reflection.trivial.declaredfields.Examinee$MyInner
Modifiers: final
Type: class samples.reflection.trivial.declaredfields.Examinee
Generic Parameter Type: samples.reflection.trivial.declaredfields.Examinee
Is Synthetic: true
Annotations: 

Public only fields:
"#,
    );
}

#[test]
fn should_support_generic_signatures_in_reflection() {
    assert_success(
        "samples.reflection.trivial.genericsignature.GenericSignatureExample",
        r#"Class: abstract class samples.reflection.trivial.genericsignature.Box<T extends java.lang.Comparable<T> & java.io.Serializable,E extends java.lang.Exception>
  bounds of T: [java.lang.Comparable<T>, interface java.io.Serializable]
  bounds of E: [class java.lang.Exception]
  generic superclass: java.util.AbstractList<T>
  generic interfaces: [java.lang.Comparable<samples.reflection.trivial.genericsignature.Box<T, E>>, interface java.io.Serializable]
Class: class samples.reflection.trivial.genericsignature.Box$Item
  generic superclass: class java.lang.Object
  generic interfaces: [java.lang.Comparable<samples.reflection.trivial.genericsignature.Box<T, E>$Item>]
Class: class samples.reflection.trivial.genericsignature.Plain
  generic superclass: class java.lang.Object
  generic interfaces: []
Class: int
  generic superclass: null
  generic interfaces: []
Class: java.lang.String[]
  generic superclass: class java.lang.Object
  generic interfaces: [interface java.lang.Cloneable, interface java.io.Serializable]
Field: java.util.Map<java.lang.String, ? super T> samples.reflection.trivial.genericsignature.Box.values
  generic type: java.util.Map<java.lang.String, ? super T>
Field: T[] samples.reflection.trivial.genericsignature.Box.array
  generic type: T[]
Field: T samples.reflection.trivial.genericsignature.Box$Item.value
  generic type: T
Field: java.lang.String samples.reflection.trivial.genericsignature.Plain.name
  generic type: class java.lang.String
Constructor: <V> samples.reflection.trivial.genericsignature.Box(T,java.util.List<? extends V>) throws E
  type parameters: [V]
  generic parameter types: [T, java.util.List<? extends V>]
  generic exception types: [E]
Method: <R extends java.lang.Number> java.util.List<R> samples.reflection.trivial.genericsignature.Box.convert(java.util.function.Function<? super T, ? extends R>,T[]) throws E
  type parameters: [R]
  generic parameter types: [java.util.function.Function<? super T, ? extends R>, T[]]
  generic return type: java.util.List<R>
  generic exception types: [E]
Method: java.lang.String samples.reflection.trivial.genericsignature.Plain.rename(java.lang.String)
  type parameters: []
  generic parameter types: [class java.lang.String]
  generic return type: class java.lang.String
  generic exception types: []
"#,
    );
}

#[test]
fn should_support_string_concat_helper() {
    assert_success("java.lang.StringConcatHelperExample", "abc\n");
}

#[test]
fn should_support_string_concat_factory() {
    assert_success(
        "samples.reflection.stringconcat.StringConcatFactoryExample",
        "abc\n",
    );
}

#[test]
fn should_support_bootstrap_method_invoker() {
    assert_success(
        "java.lang.invoke.BootstrapMethodInvokerExample",
        r#"--- Simulating `invokedynamic` for concat('a','b','c') ---
--- Calling BootstrapMethodInvoker.invoke directly ---
CallSite's Dynamic Invoker: MethodHandle(String,String,String)String
--- Executing the final linked MethodHandle ---
Result of invokeExact("a", "b", "c"): abc

--- Simulating `invokedynamic` for custom bootstrap method ---
[BSM]: customBootstrap called!
  > invokedName: myCustomAdd
  > invokedType: (int,int)int
  > Linking to target: MethodHandle(int,int)int
Executing add(10, 20)
Custom BSM Result: 30

--- Simulating `invokedynamic` for lambda expression ---
Executing lambda body: format('User', 123)
Lambda Result: User-123
"#,
    );
}

#[test]
fn should_support_composite_pattern() {
    assert_success(
        "samples.patterns.composite.CompositePattern",
        r#"Assassin(100) says: Target acquired.
Assassin(110) says: Target acquired.
Soldier(2) says: For honor!
Army attack power is 222
"#,
    );
}

#[test]
fn should_let_no_thread_see_an_order_that_java_forbids() {
    // Two threads that each write a volatile field and then read that of the other; values written
    // before a volatile write, for who read that; objects with final fields, and lambdas, handed
    // over by a field, a static field and an array with no lock; the halves of a `long` and of a
    // `double`; and loops that wait for a volatile field. Each line counts what must not be seen, in
    // some hundred thousand tries.
    assert_success(
        "samples.concurrency.orderofaccesses.OrderOfAccessesExample",
        r#"neither thread saw the other's volatile write: 0
nor its write of a volatile field: 0
older than a volatile told: 0
objects that were not whole: 0, lambdas: 0
torn in two: 0
loops that ended: 20
"#,
    );
}

#[test]
fn should_make_the_objects_of_lambdas_in_loops() {
    // Each shape of a lambda, made thousands of times at one place: one that captures nothing is
    // one object, and one that captures something is a new one each time, with values of every
    // type in it. Also a method reference with a null receiver, constructors, a lambda that can
    // be serialized, objects that are kept through collections, and call sites that eight threads
    // link at once. The output is the same on the reference JVM.
    assert_success(
        "samples.javacore.invokedynamic.lambdasinloops.LambdasInLoopsExample",
        r#"nothing captured: one object true, sum 899970000
captured numbers: new objects true, sum 257698487775000
captured of each type: false -73 -31221 j -2999 3297435371700224 749.75 374.875 text [2999, -2999], hash -1667321339
captured this: 899820000
constructors: 8999999990000 60000
inside small methods: 1349955000
a null receiver: 11880 30
serializable: true, number 2999
kept through collections: 300 13515000
linked by many threads: one object true, thread 0 is late, thread 7 is late
"#,
    );
}

#[test]
fn should_support_lambdas() {
    assert_success(
        "samples.javacore.invokedynamic.lambda.LambdaExample",
        r#"Length: 13
invoke dynamic
Hello from method reference!
Result: 15
Result: 5
Result: 50
Result: 2
Joined numbers: 1, 2, 3, 4
1 2 3.0 true 4 5.0 test 10
Captured: 1, 2, 3.0, true, 4, 5.0, test, 10
startsWith 'dyn'? true
BigInteger add: 123
Sorted: apple
Sorted: banana
Sorted: cherry
10 * 7 = 70
Triple 6: 18
"#,
    );
}

/// Whether the VM under test has the events of the level `trace`, which trace its instructions:
/// a build with debug assertions has, as a debug build is and the release builds of CI are. A
/// build without them leaves the events out, for what asking about each costs the interpreter.
/// The tests are built as the VM is, so what is true of them is true of it.
fn the_build_traces_instructions() -> bool {
    cfg!(debug_assertions)
}

/// What `InstructionTraceExample` writes with `log` as `RUST_LOG`, line by line. In a build that
/// leaves the trace events out, it has to be what the program writes and nothing else: then
/// `None`, as the test has nothing of a trace to look at.
///
/// The program is interpreted, whatever the run of the tests gives every VM: an instruction is
/// traced by its handler, and one that the just-in-time compiler made machine code of has none.
fn lines_with_the_log(log: &str) -> Option<Vec<String>> {
    let envs = HashMap::from([("RUST_LOG".to_string(), log.to_string())]);
    let output = utils::get_output_with_raw_args_and_envs(
        &["-Xint", "samples.tracing.InstructionTraceExample"],
        envs,
    );
    if the_build_traces_instructions() {
        return Some(output.lines().map(str::to_string).collect());
    }
    assert_eq!(output, "7\n", "a build without trace events traces");
    None
}

#[test]
fn should_trace_an_instruction_in_the_span_of_its_class_and_line() {
    // With the instructions traced, the interpreter makes a span for each of them, of the class
    // and the line it is on, and what the instruction logs is in that span. The span is made only
    // when somebody traces: here the loop, for the spans, and the conversions, for one
    // instruction to look for among few. A build without debug assertions has no trace events:
    // there the program writes its number, and the log nothing.
    let Some(lines) = lines_with_the_log(
        "rusty_jvm::vm::execution_engine::engine=trace,\
         rusty_jvm::vm::execution_engine::ops_conversion_processor=trace",
    ) else {
        return;
    };
    let lines: Vec<&str> = lines.iter().map(String::as_str).collect();

    assert!(
        lines.contains(&"TRACE {samples/tracing/InstructionTraceExample:10}: I2L -> 7->7"),
        "the conversion of line 10 is not traced in its span"
    );
    // the program runs as it does untraced
    assert!(lines.contains(&"7"), "the program did not print its number");
    // The span is left with its instruction. One that outlived it would be around the spans of
    // the instructions after it, and they would be traced in both.
    let in_the_span_of_line_10: Vec<&&str> = lines
        .iter()
        .filter(|line| line.contains("{samples/tracing/InstructionTraceExample:10}"))
        .collect();
    assert_eq!(
        in_the_span_of_line_10.len(),
        1,
        "{in_the_span_of_line_10:?}"
    );
    // and the instructions println runs are traced, each in a span of its own class
    assert!(
        lines
            .iter()
            .any(|line| line.starts_with("TRACE {java/io/PrintStream:")
                || line.starts_with("TRACE {java/lang/Long:")
                || line.starts_with("TRACE {java/lang/String")),
        "nothing println runs is traced"
    );
}

#[test]
fn should_trace_an_instruction_without_a_span_when_the_loop_is_not_traced() {
    // only the conversions are traced: nobody asks for the spans, and none is made
    let Some(lines) =
        lines_with_the_log("rusty_jvm::vm::execution_engine::ops_conversion_processor=trace")
    else {
        return;
    };
    let lines: Vec<&str> = lines.iter().map(String::as_str).collect();

    assert!(
        lines.contains(&"TRACE I2L -> 7->7"),
        "the conversion is not traced bare"
    );
    assert!(lines.contains(&"7"), "the program did not print its number");
}

#[test]
fn should_tell_the_log_why_the_vm_runs_a_method() {
    // When the VM runs a method by itself, a class initializer or a method one of its own
    // functions calls, the log of the engine tells why. The reason is put into words only for
    // the log: here it is asked for, and has the words it had when it was made for every run.
    let Some(lines) = lines_with_the_log("rusty_jvm::vm::execution_engine::engine=trace") else {
        return;
    };
    let lines: Vec<&str> = lines.iter().map(String::as_str).collect();

    for run in [
        "static initialization jdk/internal/misc/UnsafeConstants",
        "invoke java/lang/Thread.<init>:(Ljava/lang/ThreadGroup;Ljava/lang/String;)V \
         Some(\"creation of the thread of an attached OS thread\")",
        "invoke samples/tracing/InstructionTraceExample.main:([Ljava/lang/String;)V None",
    ] {
        let told = format!("TRACE @@@ Entering execute: {run}");
        assert!(
            lines.contains(&told.as_str()),
            "the log does not tell: {run}"
        );
    }
    assert!(lines.contains(&"7"), "the program did not print its number");
}

#[test]
fn should_support_regex() {
    assert_success(
        "samples.regex.regexexample.RegexExample",
        r#"Full match: support@example.com
Username: support
Domain: example.com
---
Full match: sales@example.org.
Username: sales
Domain: example.org.
---
Censored text: Contact us at [email hidden] or [email hidden]
User: Alice
  Email: alice@example.com
  Username: alice
  Domain: example.com
  > Corporate email detected!

User: Bob
  Email: bob@EXAMPLE.org
  Username: bob
  Domain: EXAMPLE.org

User: Carol
  Email: carol@sub.example.co.uk
  Username: carol
  Domain: sub.example.co.uk

"#,
    );
}

#[test]
fn should_support_java_streams() {
    assert_success(
        "samples.javacore.streams.streamexamples.StreamExamples",
        r#"a
b
c
Lengths: [5, 3, 7]
Even numbers: [0, 2, 4, 6, 8]
Sum 1 to 5: 15
Joined: a-b-c
Grouped: {a=[apple, apricot], b=[banana, blueberry]}
Flattened: [a, b, c, d, e]
First 5 squares: [1, 4, 9, 16, 25]
Custom collected: APPLE BANANA PEAR
Product (parallel): 362880
"#,
    );
}

#[test]
fn should_keep_the_permit_of_a_thread_until_it_parks() {
    // Once a thread is unparked, its next LockSupport.park returns at once, however long after
    // and whatever the thread did in between: the permit is the thread's own, and nothing else
    // that makes the thread wait takes it. A thread sleeps after it was unparked, and is
    // unparked while it sleeps; it is unparked three times, which is one permit; it is unparked
    // as soon as it is started, well before it parks; it is interrupted in its sleep, which
    // grants the permit as an unpark does. Eight threads are unparked and then run code no
    // thread ran before, all at once, where each waits for another to make what the VM makes
    // of a method once. Each probe is a parkNanos of ten seconds, which returns at once if the
    // permit is there. Output matches the reference JVM.
    assert_success(
        "samples.concurrency.parkpermit.ParkPermitExample",
        r#"unparked, then asleep for its time: true, and the permit is there after: true
unparked while asleep, it slept its time: true, and the permit is there after: true
unparked three times, the permit is there: true, and once only: true
unparked as soon as it was started, the permit is there when it parks: true
interrupted in its sleep: true, well before its time: true, with the permit granted: true, and once only: true
unparked before they ran code no thread had run before, of 8 threads the permit is there for: 8 (264)
"#,
    );
}

#[test]
fn should_have_one_class_for_the_threads_that_use_it_first_at_once() {
    // A class that a thread finds has its `Class`, and is the one class of its name. Eight
    // threads use a class for the first time at the same moment, twelve classes one after the
    // other: an instance of it, its `Class`, a static field of it and an array of arrays of it,
    // in a different order from class to class. Every thread gets the same `Class`, the same
    // types of arrays and the same static field, and the class is initialized one time. Then
    // the threads make, by reflection and at the same moment, arrays of a type none made
    // before, of the arrays of the round before, sixty deep for three types of elements. No
    // thread fails. Output matches the reference JVM.
    assert_success(
        "samples.concurrency.firstuse.ClassFirstUseExample",
        r#"twelve classes, each first used by eight threads at once: failed [], the same for every thread true, the right ones true
a class has one set of static fields: true, initialized 12 times
one hundred and eighty types of arrays, each first made by eight threads at once: failed [], the same for every thread true
each is of arrays of the one before: true, the last ones [60 of I, 60 of Ljava.lang.String;, 60 of Lsamples.concurrency.firstuse.ClassFirstUseExample$Leaf;]
"#,
    );
}

#[test]
fn should_call_the_native_method_it_called_before() {
    // What the calls of a native method have in common is found the first time and kept with
    // the method. One instruction calls a native method of every shape two thousand times: with
    // no arguments and with five, static and on an object, taking and giving back values of one
    // chunk and of two, the bits of the largest and the oddest of them among those. A static
    // method of the class above is called by the name of the class below, and is the method of
    // the class above. A method throws, and is called again right after and does not: the length
    // of an array is asked of an object that is none, and of none at all. A method runs Java
    // while it is called, the initializer of a class it loads; and eight threads call methods
    // at once that none of them has called before. Output matches the reference JVM.
    assert_success(
        "samples.natives.calls.NativeCallsExample",
        r#"an instruction calls a native method of every shape: false true [0, 249754, 250005, 250256, 250507, 0, 0, 0] -9223372036854775808 2143289344 Infinity, checks 3097475056784095627
a static method of the class above, by the name of the class below: 1001
a method that throws, and then does not: ClassNotFoundException Object IllegalMonitorStateException notified IllegalArgumentException NullPointerException 3 NullPointerException NegativeArraySizeException 2; ClassNotFoundException Object IllegalMonitorStateException notified IllegalArgumentException NullPointerException 3 NullPointerException NegativeArraySizeException 2; ClassNotFoundException Object IllegalMonitorStateException notified IllegalArgumentException NullPointerException 3 NullPointerException NegativeArraySizeException 2;
a method that runs Java: Loaded 43
eight threads on methods called for the first time: [8000, 8000, 8000, 8000, 8000, 8000, 8000, 8000]
"#,
    );
}

#[test]
fn should_load_and_store_the_elements_of_an_array() {
    // An instruction loads an element of an array and stores one as a value, with one look at
    // the array. One instruction loads and stores an element of every type two thousand times,
    // the values that take all the bits of an element among them; what is smaller than an int
    // comes back with its sign, and a char with none. An index before the first element or past
    // the last, the smallest and the largest an int can be among them, is an
    // ArrayIndexOutOfBoundsException with HotSpot's message, to load as to store, and writes
    // nothing; no array is a NullPointerException. An array of objects takes what its own type
    // takes, and its bounds come before that. System.arraycopy copies elements by the lot to
    // another array and onto their own, towards the end and towards the start; references into
    // an array that may not take them go one by one, as far as the first it does not take; a
    // copy out of bounds or between types that do not go together is refused with HotSpot's
    // message. Eight threads write elements next to one another, of one byte and of eight, and
    // an array alone holds its objects through collections. Output matches the reference JVM.
    assert_success(
        "samples.arrays.elements.ArrayElementAccessExample",
        r#"an instruction loads and stores an element of every type: false 127 63542 31655 1993005979 -664.3333 -9223363476984924985 9.01551221094441E304 true null [94905, 95570, 94240], checks -2874551459310613006
what is smaller than an int has its sign: [-56, 127, -128, 127] [-25536, 32767, -32768, 32767] 65535 0 65535 truefalse [-0.0, NaN, 1.4E-45, -Infinity] 138467
no element out of the bounds: ok; ArrayIndexOutOfBoundsException (Index 3 out of bounds for length 3); ArrayIndexOutOfBoundsException (Index -1 out of bounds for length 3); ArrayIndexOutOfBoundsException (Index -2147483648 out of bounds for length 3); ArrayIndexOutOfBoundsException (Index 2147483647 out of bounds for length 3); ArrayIndexOutOfBoundsException (Index 536870912 out of bounds for length 3); ArrayIndexOutOfBoundsException (Index 2 out of bounds for length 2); ArrayIndexOutOfBoundsException (Index 2 out of bounds for length 2); ArrayIndexOutOfBoundsException (Index 1 out of bounds for length 1); ArrayIndexOutOfBoundsException (Index -7 out of bounds for length 1); ArrayIndexOutOfBoundsException (Index 0 out of bounds for length 0); [0, 0, 1][0, 0][null]
and none of no array: NullPointerException NullPointerException NullPointerException NullPointerException
an array of objects takes what its type takes: ok; ArrayStoreException (java.lang.Integer); ok; ok; ArrayStoreException (java.lang.Long); ok; ArrayStoreException ([J); ok; ArrayIndexOutOfBoundsException (Index 2 out of bounds for length 2); xnull7null3nully
copied by the lot: [0, 0, 0, 0, 0, 3, 4, 5, 6, 0][1, 2, 1, 2, 3, 4, 5, 8][-1, 2, 9223372036854775807, 4, 4][-1, -1, 2, -3, 4]defghfgh[0.5, -1.5, NaN, 0.0, 0.0][null, a, a, b, null, d]23true
a copy refused: ok; ArrayStoreException (arraycopy: element type mismatch: can not cast one of the elements of java.lang.Object[] to the type of the destination array, java.lang.String); [a, b, null, null][x, y, null]; ArrayIndexOutOfBoundsException (arraycopy: last source index 7 out of bounds for int[5]); ArrayIndexOutOfBoundsException (arraycopy: last destination index 4 out of bounds for int[3]); ArrayIndexOutOfBoundsException (arraycopy: source index -1 out of bounds for int[5]); ArrayIndexOutOfBoundsException (arraycopy: length -1 is negative); ArrayStoreException (arraycopy: type mismatch: can not copy int[] into long[]); ArrayStoreException (arraycopy: type mismatch: can not copy int[] into object array[]); ArrayStoreException (arraycopy: type mismatch: can not copy object array[] into int[]); ArrayStoreException (arraycopy: source type java.lang.String is not an array); NullPointerException
eight threads on neighbours: [0, -120, 16, -104, 32, -88, 48, -72][0, 5000, 10000, 15000, 20000, 25000, 30000, -30536][0, 21474836555000, 42949673110000, 64424509665000, 85899346220000, 107374182775000, 128849019330000, 150323855885000][0, 5000, 10000, 15000, 20000, 25000, 30000, 35000]
held by an array alone, through collections: 227600
"#,
    );
}

#[test]
fn should_read_and_write_the_static_field_an_instruction_found_before() {
    // An instruction that reads or writes a static field finds the field once and goes by it
    // after. One instruction reads and writes a field of every type two thousand times, the
    // values that take all the bits of a word among them. A field is named by the class below
    // the one that declares it, which that does not initialize. A field of an interface is the
    // same object each time. A field is read by the initializer of its class and, while that
    // still runs, by seven other threads, which wait for it to end and read what it left; a
    // field of a class that failed to initialize fails each time it is read or written. What a
    // method handle sets an instruction reads, and what it sets a method handle reads; a
    // variable handle compares and swaps a field of two chunks. Eight threads add to one field
    // a step at a time and lose none, and a field alone holds an object through collections.
    // Output matches the reference JVM.
    assert_success(
        "samples.fields.staticaccess.StaticFieldAccessExample",
        r#"an instruction reads and writes a field of every type: false -87 63536 31553 1999005997 -666.3333 -9223363451215121119 8.988465674311578E304 true 666334, checks -3090243723495281357
the field of the class above, by the name of the class below: 166669500 499503, initialized Parent, then Parent Child for 5
a field of an interface: 1000 shared!
a field read while its class is initialized: of 8 threads 8 read what it left, and the initializer saw 1, then 43
a field of a class that failed to initialize: ExceptionInInitializerError NoClassDefFoundError NoClassDefFoundError NoClassDefFoundError
set by a method handle and a variable handle: 5000000007 -6000000011 false true 2199023255552 2199023255552 2199023255555
added to by eight threads: 16000
held by a static field alone, through collections: 10180000 null
"#,
    );
}

#[test]
fn should_make_and_cast_by_the_class_an_instruction_found_before() {
    // `new`, `checkcast` and `instanceof` find the class they name once and go by it after. One
    // instruction makes two thousand instances, each with fields of its own. The class is
    // initialized by the first instance and by no other; its initializer makes instances of it,
    // and seven other threads that make one while it still runs wait for it to end; a class
    // that failed to initialize fails each time an instance of it is asked for. One instruction
    // casts, and one tests, objects of eleven classes, an enum constant, a lambda and arrays
    // among them, two hundred times each; arrays are told by what they are arrays of; null is
    // cast to anything and is an instance of nothing. A class is named by a cast and by a test
    // before an instance of it is made, which does not initialize it. Eight threads make, test
    // and cast at once. Output matches the reference JVM.
    assert_success(
        "samples.javacore.namedclasses.NamedClassesExample",
        r#"an instruction makes two thousand instances: 1999000, each with fields of its own: true
the class is initialized by the first: [before the first, Counted initialized, after the fifth], made 5
instances made by the initializer of their class: 1 9, and after it: 18
instances made while their class is initialized: of 24, 24 saw what the initializer left
an instance of a class that failed to initialize: ExceptionInInitializerError NoClassDefFoundError NoClassDefFoundError
an instruction casts objects of eleven classes: 7600 5600, refused 3200
the last it refused: class java.lang.Double cannot be cast to class samples.javacore.namedclasses.NamedClassesExample$Shape (java.lang.Double is in module java.base of loader 'bootstrap'; samples.javacore.namedclasses.NamedClassesExample$Shape is in unnamed module of loader 'app')
an instruction tests objects of eleven classes: yyynnnnnynn 800 400 800
arrays, as arrays of objects, shapes, numbers, ints and arrays: O---- O-N-- ---I- O---- O---2 OS--- O----, cast: 6, refused 1
null is cast, and is an instance of nothing: 1000
a class named before an instance of it is made: [refused, refused, tested and cast, found 0, Lazy initialized, made, it is one]
eight threads making, testing and casting at once: 36090525
"#,
    );
}

#[test]
fn should_keep_every_object_what_it_was_made_as() {
    // A slot of the heap says where an object is, and the object tells whether it is an
    // instance or an array. Sixteen objects of both kinds, a class mirror, an enum constant and
    // arrays of arrays among them, are asked what they are five hundred times. A copy is of the
    // kind of what it copies, and its own. An instance has no length and is not cast to an
    // array, nor an array to an instance of its elements. Instances and arrays are made in
    // turn and most of them dropped, with a collection after each round: the dead give their
    // references to objects of either kind, and what is held is what it was. Six threads do the
    // same while the heap is collected. Output matches the reference JVM.
    assert_success(
        "samples.javacore.objectkinds.ObjectKindsExample",
        r#"each object is what it was made as: instance of Object; array of int with 3; instance of String; array of String with 2; instance of Integer; array of long with 0; instance of Point; array of Point with 4; instance of Colour; array of Colour with 1; array of int[] with 2; instance of Class; array of Class with 6; array of char with 2; array of Object[] with 0; array of byte with 9; and a lambda is an instance
asked five hundred times: 3000 instances, 5000 arrays, and the array of them is an array of Object with 16
a copy is of the kind of what it copies: instance of Point 5 6 1099511627776 true, array of int with 3 1 9 3, array of String[] with 2 c z shared, each its own: true true true
an instance is no array, and an array no instance of its elements: [no length: Argument is not an array, no length: Argument is not an array, length 3, false true true false true true, no cast to an array, no cast to an instance]
what is held is what it was, after the dead around it went: 480146040
six threads making both kinds while the heap is collected: 1440434520
"#,
    );
}

#[test]
fn should_keep_the_fields_of_an_instance_in_its_block() {
    // An instance is one block: what describes it, a header, and a word for every field. A new
    // instance has every field at zero; a field of every type holds the least and the most of
    // it; a field that is written leaves the others as they were. Fields of the same name in
    // three classes are each of its class. Of forty fields the first and the last of each ten
    // are written. Four hundred instances of four classes made one after the other are each as
    // they were written. A copy has the fields of what it copies and is its own. Instances
    // are held while the ones around them are collected. Output matches the reference JVM.
    assert_success(
        "samples.javacore.instanceblocks.InstanceBlocksExample",
        r#"a new instance has every field at zero: false 0 0 0 0 0.0 0 0.0 null null
a field of every type holds the least of it: true -128 65535 -32768 -2147483648 -3.4028235E38 -9223372036854775808 -1.7976931348623157E308 held 2
and the most of it: false 127 0 32767 2147483647 1.4E-45 9223372036854775807 4.9E-324 null null
a field written leaves the others as they were: 00.00.0 000 -1nullfalse -1-1-1.00.0
fields of the same name, each of its class: 1 2 3, base middle, 1099511627776 2.5 7
and each written by its class: 1 20 30, base 5, 2 0 middle
forty fields, the first and the last of each ten written: 1 -9 10 -19 twenty true 30.5 -39.5, the rest 0 true
four hundred instances of four classes, one after the other: 400 as they were written, 60000
a copy has the fields of what it copies, and is its own: 1125899906842624 7 q 40 true true true
instances held while the ones around them were collected: 80 291320
"#,
    );
}

#[test]
fn should_keep_the_elements_of_an_array_in_its_block() {
    // An array is one block: its type, how many bytes its elements take, and the elements.
    // Arrays of nine types of element and of every length up to 33, across the words they
    // take, are written at both ends, and nothing else of them changes. Two hundred arrays
    // made one after the other are each as they were filled, and refuse an element past their
    // end. Copies have the elements of what they copy. Arrays of arrays of all lengths, an
    // array of two million of which three elements are written, and arrays held while the
    // ones around them are collected. Output matches the reference JVM.
    assert_success(
        "samples.arrays.blocks.ArrayBlocksExample",
        r#"arrays of nine types of element and of every length up to 33: 278538509, untouched elements 496
two hundred arrays, each filled to its end: 200 as they were filled, 200 refused an element past the end
copies: [1, 5, 9223372036854775807] of [1, -2, 9223372036854775807], nteen let, 20 0 s, [0, 0, 0, 0, 0, 0, 2, 3, 4], true true 1420901491
arrays of arrays: 2229 8 0 [30, 31, 32] -1
large arrays: 2000000 0 -7 7, 30001 862 44
arrays held while the ones around them were collected: 300 34119622
"#,
    );
}

#[test]
fn should_make_arrays_of_the_type_an_instruction_found_before() {
    // `newarray`, `anewarray` and `multianewarray` find the type of their array once and go by
    // it after. An instruction for each type of primitives and for seven types of references
    // makes five hundred arrays, of zeros and of nulls, each its own. The type of an array is
    // one, whether an instruction, a constant, reflection or another class made the array, and
    // says what the array takes. One instruction makes two thousand arrays of arrays of arrays
    // of all lengths, an array without elements among them, and arrays made down to a level
    // only. A length below zero is refused at any level, below an array without elements too,
    // and the instruction makes the next array. Arrays of arrays that are held stay as they
    // were made through collections. Eight threads make arrays at once by instructions none
    // ran before. Output matches the reference JVM.
    assert_success(
        "samples.arrays.types.ArrayTypesExample",
        r#"an instruction for each type of primitives, five hundred times: [Z [C [F [D [B [S [I [J 11952
an instruction makes two thousand arrays of ints: of zeros true, each its own true
an instruction for each of seven types of references: [Ljava.lang.Object; [Ljava.lang.String; [Lsamples.arrays.types.ArrayTypesExample$Shape; [Lsamples.arrays.types.ArrayTypesExample$Square; [[I [[Ljava.lang.String; [[[Lsamples.arrays.types.ArrayTypesExample$Shape; 8722, of nulls true
the type of an array is one, whatever made the array: [true, true, true, true, true, true, true, true, false, false, false, false, false]
an array takes what its type says: [refused java.lang.Integer, refused java.lang.String, refused [J, refused [Ljava.lang.Object;], and holds kept true 3 5
arrays of arrays: [[I of [I, 2 by 3; [[[Ljava.lang.String; of [[Ljava.lang.String; of [Ljava.lang.String;, 2 by 3 by 4
each row is its own: true true true, 5 0 last null null
an instruction makes two thousand arrays of arrays of arrays: 335976
arrays made down to a level: [[[I [[I 3 null, [[J 0, [[[J 3 [[J 0, [Ljava.lang.Object; 0
a length below zero is refused: [-1, -2, -3, -4, -5, -6, -7, -9, made [[[Ljava.lang.String;]
an instruction that refused a length makes the next array: made 540, refused 240
arrays of arrays that are held stay as they were made: 47250 true
eight threads making arrays by instructions none ran before: 18344
"#,
    );
}

#[test]
fn should_call_what_an_instruction_called_before() {
    // An instruction that calls finds its method once and calls the same after. One instruction
    // calls on objects of one class, of two and of eleven, enum constants, lambdas and an
    // anonymous class among them, and on each of them again after it has seen them all; on
    // arrays of several types as on instances. One name is called by as the method of the class
    // above and as the method of the object. A static method that touches nothing of its class
    // is called by the initializer of the class and, while that still runs, by seven other
    // threads, which wait for it to end; a static method of a class that failed to initialize
    // fails each time it is called; one is called by the name of a class below its own. A
    // method takes arguments of one chunk and of two, holds the monitor it is synchronized on,
    // is called on null and throws, between calls that return. Handles of three kinds are
    // invoked by one instruction, and eight threads call on objects of many classes at once.
    // Output matches the reference JVM.
    assert_success(
        "samples.javacore.calltargets.CallTargetsExample",
        r#"an instruction calls on one class: 1694, on two: 442, on eleven: 34490
and on each of them after: 140 28 9 9 56 840 691 928 55 196 -28
they are a square, a shape, a dot, UNIT, DOUBLE, a cube, a shape, a shape, a shape, a shape, a shape
the method of the class above, and the method of the object: 20024 20019 20024 20019 20024 20019
on arrays as on instances: int[] [I; String text; long[] [J; String[] [Ljava.lang.String;; Integer 7; int[][] [[I; double[] [D; Character c, and so the second time
arrays cloned: 20
a static method called while its class is initialized: of 8 threads 8 waited, and the initializer saw 1, then 43
a static method of a class that failed to initialize: ExceptionInInitializerError NoClassDefFoundError NoClassDefFoundError
a static method called by the name of a class below: 40, 10 times
arguments of one chunk and of two: 343597510286 and 25769803784, in a synchronized method: true
a call on null and a call that throws, between calls that return:  (no 0)  null 2  (no 3) 4  null  (no 6) 7
handles of three kinds invoked by one instruction: 2603
eight threads calling on objects of many classes at once: 198831 198820 198886 198886 198845 198818 198830 198818
"#,
    );
}

#[test]
fn should_support_fork_join_framework_slowtest() {
    // Exercises the ForkJoin framework (RecursiveTask/RecursiveAction/custom & common pools,
    // fork/join, invokeAll) and parallel streams, including nested parallelism and a stress loop
    // that keeps many pool workers parking and being woken. A regression in pool worker wake-up
    // (or the Unsafe/VarHandle CAS primitives the pool coordinates through) deadlocks the pool, so
    // this test would hang instead of producing the deterministic output below.
    assert_success(
        "samples.concurrency.forkjoin.ForkJoinExamples",
        r#"RecursiveTask sum 1..10000 = 50005000
RecursiveAction doubled sum = 16000
Custom pool sum = 5000, parallelism = 3
invokeAll sum = 12000
parallel LongStream sum = 5000050000
parallel product 1..12 = 479001600
parallel evens: count = 10000, first = 0, last = 19998
parallel partition %3: divisible = 3334, rest = 6666
nested parallel total = 25025000
stress loop 40 iterations consistent = true
DONE
"#,
    );
}

#[test]
fn should_support_atomic_compare_and_exchange() {
    // Focused guard for the `compareAndExchange`/`compareAndSet` primitives that ForkJoin coordinates
    // through: AtomicInteger/AtomicLong route to `Unsafe.compareAndExchangeInt/Long`, AtomicReference
    // to the reference CAS. `compareAndExchange` returns the witness (prior) value.
    assert_success(
        "samples.concurrency.atomics.AtomicCasExamples",
        r#"int witness on success = 10
int witness on failure = 20
int value = 20
int compareAndSet fail = false
int compareAndSet ok = true
int getAndAdd = 40 -> 42
long witness on success = 5000000000
long compareAndSet ok = true
long value = 7000000000
ref witness on success = a
ref witness on failure = b
ref compareAndSet ok = true
ref value = c
ref updateAndGet = c!
"#,
    );
}

#[test]
fn should_support_var_handle_compare_and_exchange() {
    // Directly drives VarHandle compareAndSet / compareAndExchange / weakCompareAndSet on int and
    // reference instance fields, incl. the witness-returning compareAndExchange. Fields narrower
    // than an int are covered by `should_support_var_handle_access_modes`.
    assert_success(
        "samples.concurrency.varhandle.VarHandleCasExamples",
        r#"int compareAndSet ok = true
int compareAndExchange witness = 20
int compareAndExchange fail witness = 30
int compareAndExchangeAcquire witness = 30
int compareAndExchangeRelease witness = 40
int weakCompareAndSet = true
int weakCompareAndSetPlain = true
int weakCompareAndSetAcquire = true
int weakCompareAndSetRelease = true
int value = 90
ref compareAndSet ok = true
ref compareAndExchange witness = b
ref compareAndExchange fail witness = c
ref weakCompareAndSet = true
ref value = d
"#,
    );
}

#[test]
fn should_give_a_method_handle_few_arguments_and_many() {
    // Call sites of lambdas that capture nothing, one value and twelve slots of values,
    // constructors with none and with nine slots of arguments, by handles, and handles with some
    // of their arguments bound: strings that only the call holds beside values of one slot and
    // of two. Three hundred rounds. Output matches the reference JVM.
    utils::assert_same_as_reference_jvm(
        &[],
        "samples.reflection.methodhandle.manyarguments.ManyArgumentsOfHandlesExample",
        ExecutionResult::Success,
    );
}

#[test]
fn should_access_a_field_by_a_method_handle() {
    // Fields of every type read and written through method handles: of an object of a class
    // below the one that declares the field, with a field of the same name in both classes, and
    // static ones, the first of which initializes its class. A handle that is called on null
    // throws. The records of the fixture, whose methods go over their fields by handles, are
    // written out, compared, and the keys of a map. Output matches the reference JVM.
    utils::assert_same_as_reference_jvm(
        &[],
        "samples.reflection.methodhandle.fields.FieldHandlesExample",
        ExecutionResult::Success,
    );
}

#[test]
fn should_run_an_access_of_the_types_of_its_var_handle_in_a_frame() {
    // Accesses that are written with the types of the handle: of fields of each width, static
    // fields, one of them of a class that the access initializes, and elements of arrays. What
    // an access throws (a null object, an index out of bounds, a write of a final field) gets to
    // the handler of the method that has the access, with that line in its stack trace. The same
    // accesses run twenty thousand times in a loop. Output matches the reference JVM.
    utils::assert_same_as_reference_jvm(
        &[],
        "samples.reflection.varhandle.VarHandleOwnTypesExample",
        ExecutionResult::Success,
    );
}

#[test]
fn should_take_a_var_handle_call_by_the_types_of_its_place() {
    // Calls of a VarHandle from many places in the code, each with its own types: with the
    // types of the handle, with wider numbers, boxes and classes above and below, and with a
    // result that is not used. A call takes its arguments and gives its result as its place
    // has them, each time it runs: fields of an object, static fields and elements of arrays
    // are read, written, compared and set and exchanged so, three hundred rounds over, and
    // through the atomic classes that are made of handles. A call that cannot be converted,
    // and a call of other types to a handle with exact behavior, throw a
    // WrongMethodTypeException with the words of the JDK. Output matches the reference JVM.
    assert_success(
        "samples.concurrency.varhandlecallsites.VarHandleCallSitesExample",
        r#"read as it is: 1 2 0.5 held name
written as it is: 5 1099511627776 -2.25 renamed
an int read as: 5 5.0 5 5, a long as a Number 1099511627776
written from narrower types and boxes: -3 97 3.0
references read as: renamed renamed held 2.5
a result that is not used: taken 7
compare and set: true false true false true true
exchanged: 70 1000 again 12 71
fields now: 327 1005 3.0 null last 2.5
a static field: 100 100 105 label relabelled true null
elements: 20 1 10 z a first true 30
a String for an int: WrongMethodTypeException (cannot convert MethodHandle(VarHandle,Cell,int)void to (VarHandle,Cell,String)void)
an int read as a String: WrongMethodTypeException (cannot convert MethodHandle(VarHandle,Cell)int to (VarHandle,Cell)String)
an Integer for a String: ClassCastException
no object: NullPointerException
too many arguments: WrongMethodTypeException (cannot convert MethodHandle(VarHandle,Cell,int)void to (VarHandle,Cell,int,int)void)
exact, with its own types: taken 42
exact, with a long: WrongMethodTypeException (handle's method type (Cell,int)void but found (Cell,long)void)
exact, read as a long: WrongMethodTypeException (handle's method type (Cell)int but found (Cell)long)
three hundred rounds: 90000 300 45855 last
an AtomicReference and an AtomicBoolean: 600 start false start END
"#,
    );
}

#[test]
fn should_read_write_and_exchange_by_an_object_and_an_offset() {
    // What the JDK does by an object and an offset in it (jdk.internal.misc.Unsafe), through
    // its own classes: reads, writes and compare-and-set of an int, a long and a reference in
    // the fields of an object, those of its class and those of the class above it, with the
    // other fields and another object left as they were; in the static fields of a class; in
    // the elements of arrays of ints, longs and references; and of values of each size among
    // the bytes of an array, at any offset and in both byte orders. Arrays of bytes are
    // compared eight bytes at a time, and four threads that add at once lose nothing. Output
    // matches the reference JVM.
    assert_success(
        "samples.concurrency.atomicaccess.AtomicAccessExample",
        r#"fields at first: 1 2 three 4 5 six
read: 1 2 three 4 5 six
after a write of each: -7 -9223372036854775808 3.5 2147483647 -1 null
the other object: 1 2 three 4 5 six
an int set if it is as expected: false true 100
a long set if it is as expected: false true 1099511627776
a reference set if it is as expected: false true yes
of the subclass: true true true false
added to: 100 -95 2199023255552 -2147483647 -2 3
exchanged: -95 yes named
fields at last: 0 2199023255552 last 3 -3 end
the other object: 1 2 three 4 5 six
static fields read: 10 20 thirty
after a write of each: -11 1125899906842624 named
set if as expected: false true true true false
added to and exchanged: 12 -3 renamed
static fields at last: 42 -10 null
arrays: [-1, 0, -3, 0, -5] [1099511627776, 0, 3298534883328, 0, 5497558138880] [t0, null, t2, null, t4]
set if as expected: true false true false false false true
added to and exchanged: -5 0 0 3298534883328 t4
arrays at last: [0, 0, 30, 0, 100] [0, 0, 9223372036854775807, 0, -5] [t0, second, t2, null, null]
past the end: Index 5 out of bounds for length 5
BIG_ENDIAN bytes: fe1234beefcafebabe01020304050607083fc00000c002000000000000000000
BIG_ENDIAN read: -2 1234 beef cafebabe 102030405060708 1.5 -2.25
BIG_ENDIAN read across: 34beefcafebabe01 babe0102 0
LITTLE_ENDIAN bytes: fe3412efbebebafeca08070605040302010000c03f00000000000002c0000000
LITTLE_ENDIAN read: -2 1234 beef cafebabe 102030405060708 1.5 -2.25
LITTLE_ENDIAN read across: 8cafebabebeef12 708cafe 0
as longs and ints: ffffffff1122334400000002000000000000000000000007
equal, and where not: 0=true/-1 1=true/-1/0/0/0 7=true/-1/0/3/6 8=true/-1/0/4/7 9=true/-1/0/4/8 15=true/-1/0/7/14 16=true/-1/0/8/15 17=true/-1/0/8/16 64=true/-1/0/32/63 65=true/-1/0/32/64
compared: 18 -238
four threads, two thousand rounds each: 8000 8000 [0, 8000, 0] 8005 {k0=2000, k1=2000, k2=2000, k3=2000, of0=2000, of1=2000, of2=2000, of3=2000}
"#,
    );
}

#[test]
fn should_support_atomic_arrays() {
    assert_success(
        "samples.concurrency.atomicarrays.AtomicArraysExample",
        r#"long set/get: 123456789abcdef0
long lazySet: -1311768467463790320
long plain: 7
long opaque: 8
long acquire/release: 9
long compareAndSet hit: true
long compareAndSet miss: false
long compareAndExchange hit: 123456789abcdef1
long compareAndExchange miss: 123456789abcdef2
long compareAndExchangeAcquire: 123456789abcdef2
long compareAndExchangeRelease: 123456789abcdef3
long weakCompareAndSet*: 123456789abcdef8
long getAndSet: 123456789abcdef8
long getAndAdd: 100
long addAndGet: 64
long getAndIncrement: 100
long incrementAndGet: 102
long getAndDecrement: 102
long decrementAndGet: 100
long getAndUpdate: 100
long updateAndGet: 2576980377600
long getAndAccumulate: 2576980377600
long accumulateAndGet: 2576980377605
long toString: [2576980377605, -1311768467463790320, 9]
int set/get: 5
int compareAndSet: true
int compareAndExchange: 10
int getAndAdd: 11
int incrementAndGet: 14
int updateAndGet: -1
int toString: [14, -1]
reference set/get: first
reference compareAndSet other object: false
reference compareAndSet same object: true
reference compareAndExchange: second
reference getAndSet: third
reference updateAndGet: null!
reference toString: [fourth, null!]
long get: java.lang.ArrayIndexOutOfBoundsException: Index 3 out of bounds for length 3
long compareAndSet: java.lang.ArrayIndexOutOfBoundsException: Index -1 out of bounds for length 3
long getAndAdd: java.lang.ArrayIndexOutOfBoundsException: Index 7 out of bounds for length 3
contended increments: 2000
contended high-half additions: 2000
"#,
    );
}

#[test]
fn should_read_and_write_array_elements_from_several_threads() {
    // The elements of an array are read and written with no lock, by any number of threads at
    // once. A thread that counts in an element of its own leaves those next to it as they are,
    // whatever their size: the bytes of one word take a thread each (JLS §17.6). An element two
    // threads write is always what one of them wrote, a long and a double as much as a reference.
    // Compared and swapped, an element loses no count, and a stack of links pushed on one loses no
    // link. The bytes of an array are then read and written as values of another size, through a
    // view and through a buffer, in either byte order, where a whole one lies and where none
    // does. Output matches the reference JVM.
    assert_success(
        "samples.concurrency.arrayelements.ArrayElementsExample",
        r#"each thread counted in an element of its own, of every type: true
an element two threads write is always what one of them wrote: true
counted by all threads in one element: 8000, 1f4000001f40, 64, 8000 links, and next to it: 00000nullnull
a long where a whole one lies, a long where none does, an int: [1, 2, 3, 4, 5, 6, 7, 8, 0, 0, 0, 17, 18, 19, 20, 21, 22, 23, 24, 0, -66, -70, -2, -54]
read back: 102030405060708 1112131415161718 cafebabe 5040302 1314
through a buffer: [1, -64, 4, 0, 0, 0, 0, 0, 0, 127, -128, 17, 18, 19, 20, 21, 22, 23, 24, 0, 0, -64, 63, -54] -2.5 3fc00000 1617180000c03fca ca3fc00000181716
moved within itself: [1, 2, 1, 2, 3, 4], and a copy filled: [1, -1, -1, 4, 5, 6]
"#,
    );
}

#[test]
fn should_support_var_handle_access_modes() {
    assert_success(
        "samples.concurrency.varhandle.accessmodes.VarHandleAccessModesExample",
        r#"element getVolatile: 1099511627776
element compareAndSet: true
element getAndBitwiseAnd: -1
element getAndBitwiseOr: 281470681743360
element getAndBitwiseXor: 281470681743375
element after statements: 6 9
field get: 34359738368
field compareAndSet: true
field getAndAdd: 103079215104
field getAcquire: 103079215103
static get: -7
static getAndAdd: -7
static compareAndExchange: 3
static field now: 4
lazy handle created
Lazy initialized
lazy getAndAdd: 11
lazy get: 12
final get: 42
final getVolatile: 42
final supports set: false
final set: java.lang.UnsupportedOperationException: set
final compareAndSet: java.lang.UnsupportedOperationException: compareAndSet
final field now: 42
widened argument: 0
boxed result: 1 Long
widened result: 3
unboxed argument: 9
unboxed and widened: 5
number unboxed: 7
char unboxed as int: 99
narrowed argument: java.lang.invoke.WrongMethodTypeException
boolean as int: java.lang.invoke.WrongMethodTypeException
unboxed null: java.lang.NullPointerException
unboxed other wrapper: java.lang.ClassCastException
result cast: java.lang.ClassCastException
exact get: 5
exact widened: java.lang.invoke.WrongMethodTypeException
exact boxed: java.lang.invoke.WrongMethodTypeException
exact final set: java.lang.invoke.WrongMethodTypeException
exact lazy widened: java.lang.invoke.WrongMethodTypeException
LazyExact initialized
exact lazy get: 3
byte compareAndSet: true 5
byte getAndAdd: 5 -4
byte volatile: -128
short compareAndExchange: -2 300
char getAndSet: a z
high char compareAndExchange: 65535 b
static byte getAndAdd: 100 -56
boolean compareAndSet: true true
double getAndAdd: 2.25 3.25
float compareAndSet: true -0.25
last byte compareAndSet: true -3 0
byte element getAndAdd: -3 -2
boolean element compareAndSet: true true
last short getAndSet: 0 -7
char element: q
high char element compareAndSet: true r
double element: -1.5
inherited getAndAdd: 21 22
inherited method: base 22
inherited method declared by: Base
interface field: 77
wrong type lookup: java.lang.NoSuchFieldException
"#,
    );
}

#[test]
fn should_rethrow_an_exception() {
    assert_success(
        "samples.javacore.rethrowloopexample.RethrowExample",
        "Caught in main: java.lang.AssertionError: boom\n",
    );
}

#[test]
fn should_support_class_get_declared_method() {
    assert_success(
        "samples.reflection.getdeclaredmethod.GetDeclaredMethodExample",
        r#"ofMethod found: public static samples.reflection.getdeclaredmethod.Person samples.reflection.getdeclaredmethod.Person.of(java.lang.String,int,java.lang.String[])
Person created: Person{name='Alice', age=25, hobbies=Reading, Hiking}
ageMethod found: private java.lang.String samples.reflection.getdeclaredmethod.Person.getAgeAsString()
Age as String: 25
formatNameMethod found: private java.lang.String samples.reflection.getdeclaredmethod.Person.formatName(java.lang.String)
Result: Dr. Alice
setAgeMethod found: public void samples.reflection.getdeclaredmethod.Person.setAge(int)
setHobbiesMethod found: public void samples.reflection.getdeclaredmethod.Person.setHobbies(java.lang.String[])
Updated Person: Person{name='Alice', age=30, hobbies=Swimming, Cycling}
"#,
    );
}

#[test]
fn should_support_class_get_declared_constructor() {
    assert_success(
        "samples.reflection.getdeclaredconstructorexample.GetDeclaredConstructorExample",
        r#"Person() found: private samples.reflection.getdeclaredconstructorexample.Person()
Created: John Doe (0) - Hobbies: []
Person(String name, int age) found: private samples.reflection.getdeclaredconstructorexample.Person(java.lang.String)
Created: Max (0) - Hobbies: []
Person(String name, int age) found: private samples.reflection.getdeclaredconstructorexample.Person(java.lang.String,int)
Created: Alice (30) - Hobbies: []
Person(String name, String[] hobbies) found: private samples.reflection.getdeclaredconstructorexample.Person(java.lang.String,java.lang.String[])
Created: Deborah (0) - Hobbies: [Cycling, Cooking]
Person(String name, int age, String[] hobbies) found: private samples.reflection.getdeclaredconstructorexample.Person(java.lang.String,int,java.lang.String[])
Created: Michael (42) - Hobbies: [Reading, Hiking]
"#,
    );
}

#[test]
fn should_support_compression_decompression() {
    assert_success(
        "samples.zlib.zlibexample.ZlibExample",
        r#"Original size: 35000 bytes
Original CRC32: 639401744
=== Wrapped DEFLATE ===
Level -1, Compressed size: 82, Compression ratio: 0.2342857142857143%, Decompressed CRC32: 639401744, Correct: true
Level 9, Compressed size: 82, Compression ratio: 0.2342857142857143%, Decompressed CRC32: 639401744, Correct: true
=== Raw DEFLATE (nowrap=true) ===
Level -1, Compressed size: 76, Compression ratio: 0.21714285714285714%, Decompressed CRC32: 639401744, Correct: true
Level 9, Compressed size: 76, Compression ratio: 0.21714285714285714%, Decompressed CRC32: 639401744, Correct: true
"#,
    );
}

#[test]
fn should_invoke_constructor_via_reflection() {
    utils::assert_success_with_utf8_output(
        "samples.reflection.directconstructorhandleaccessor.DirectConstructorHandleAccessorExample",
        r#"Target{byteField=-128, booleanField=true, shortField=-32768, charField=ї, intField=2000000000, floatField=3.14, longField=-9223372036854775808, doubleField=3.141592653589793, stringField='seven', objectField=[1, 2, 3], mapField={8=eight}}
Target{byteField=127, booleanField=true, shortField=32767, charField=є, intField=2147483647, floatField=1.337, longField=9223372036854775807, doubleField=3.141592653589793, stringField='seventy', objectField=[10, 20, 30], mapField={80=eighty}}
"#);
}

#[test]
fn should_box_return_values_of_natively_accessed_methods() {
    // forces Method.invoke through the VM's NativeAccessor.invoke0
    utils::assert_with_all_args(
        &["-Djdk.reflect.useNativeAccessorOnly=true"],
        "samples.reflection.nativeaccessorreturnvalues.NativeAccessorReturnValues",
        &[],
        r#"aBoolean -> true (Boolean)
aFalse -> false (Boolean)
aByte -> -7 (Byte)
aChar -> x (Character)
aShort -> 1234 (Short)
anInt -> 42 (Integer)
aLong -> 1099511627776 (Long)
aFloat -> 1.5 (Float)
aDouble -> -2.25 (Double)
aString -> str (String)
aVoid -> null
instanceLong -> 8589934607
"#,
        "",
        Success,
        0,
        HashMap::default(),
    );
}

#[test]
fn should_invoke_method_via_reflection() {
    utils::assert_success_with_utf8_output(
        "samples.reflection.directmethodhandleaccessor.DirectMethodHandleAccessorExample",
        "TargetInstance - secretMethod invoked with: byte=-128, boolean=true, short=-32768, char=ї, int=2000000000, float=3.14, long=-9223372036854775808, double=3.141592653589793, string=seven, object=[1, 2, 3], map={8=eight}\n",
    );
}

#[test]
fn should_run_the_default_method_of_the_most_specific_interface() {
    // An interface declares a method with no code, and an interface below it gives the default.
    // A class that names an interface with only the declaration first runs the default all the
    // same: named first or second, by the class above, and added by the class below. A default
    // below another default goes before it, and the method of a class before every default.
    // Then calls by each type that has the method, a default that returns a `long` and one that
    // returns nothing, and a loop of calls on objects of four classes.
    assert_success(
        "samples.inheritance.mostspecificinterface.DefaultMethodOfMostSpecificInterfaceExample",
        "declaration first: SelfChecked checks provider\n\
         default first: SelfChecked checks provider\n\
         class below: SelfChecked checks provider\n\
         default added below: SelfChecked checks provider\n\
         deeper default named last: DeeplyChecked checks provider\n\
         deeper default named first: DeeplyChecked checks provider\n\
         deeper default of the class above: DeeplyChecked checks provider\n\
         own method: OwnMethod checks provider\n\
         method of the class above: WithMethod checks provider\n\
         by the class: SelfChecked checks a\n\
         by Checked: SelfChecked checks b\n\
         by Provider: SelfChecked checks c\n\
         by SelfChecked: SelfChecked checks d\n\
         weight: 30000000000\n\
         noted: [noted by SelfChecked][noted by SelfChecked]\n\
         sum: 1999900000000400000\n",
    );
}

#[test]
fn should_perform_lookup_in_interfaces_during_invokespecial_call() {
    assert_success(
        "samples.inheritance.defaultmethodviaparent.DefaultMethodViaParentExample",
        "42\n",
    );
}

#[test]
fn should_handle_null_pointer_exceptions() {
    assert_success(
        "samples.npe.allnpeexamples.AllNPEExamples",
        // JEP 358 helpful messages. This fixture is compiled without `-g` (no LocalVariableTable),
        // so its own variables render as `<localN>`/`<parameterN>`. The two reflection lines fault
        // inside `java.lang.reflect.Field`/`Method`, which the JDK ships with a LocalVariableTable,
        // so those name the source parameter (`obj`). Output matches real `java` verbatim.
        r#"Field access: Cannot read field "x" because "<local4>" is null
Field assign: Cannot assign field "x" because "<local4>" is null
Method call (invokevirtual): Cannot invoke "String.length()" because "<local1>" is null
Method call (invokeinterface): Cannot invoke "java.lang.Runnable.run()" because "<local1>" is null
Method call on param: Cannot invoke "String.length()" because "<parameter2>" is null
Array length: Cannot read the array length because "<local1>" is null
Array access: Cannot load from object array because "<local1>" is null
Synchronization on null: Cannot enter synchronized block because "<local1>" is null
Unboxing: Cannot invoke "java.lang.Integer.intValue()" because "<local1>" is null
Throw null: Cannot throw exception because "<local1>" is null
Var args: Cannot read the array length because "<parameter1>" is null
Switch on null: Cannot invoke "String.hashCode()" because "<local2>" is null
Objects.requireNonNull: null
Objects.requireNonNull with message: Object must not be null
Method reference bound to null: null
Reflection field get: java.lang.NullPointerException: Cannot invoke "Object.getClass()" because "obj" is null
Reflection method invoke: java.lang.NullPointerException: Cannot invoke "Object.getClass()" because "obj" is null
"#,
    );
}

#[test]
fn should_produce_helpful_npe_messages_with_debug_info() {
    // Fixture compiled with `-g` (see build.rs), so its LocalVariableTable lets JEP 358 messages
    // name the null variable as written in source. Output matches real `java` verbatim.
    assert_success(
        "samples.npe.helpfulnpedebuginfo.HelpfulNpeDebugInfo",
        r#"invokeVirtualOnLocal: Cannot invoke "String.length()" because "greeting" is null
readFieldOnParam: Cannot read field "value" because "node" is null
readArrayLengthOnLocal: Cannot read the array length because "numbers" is null
loadFromArrayLocal: Cannot load from object array because "names" is null
invokeWithArgsReceiver: Cannot invoke "String.concat(String)" because "target" is null
invokeAfterCast: Cannot invoke "java.lang.CharSequence.length()" because "raw" is null
writeFieldOnLocal: Cannot assign field "value" because "node" is null
writeLongFieldOnParam: Cannot assign field "total" because "node" is null
writeReferenceFieldOnLocal: Cannot assign field "next" because "node" is null
"#,
    );
}

#[test]
fn should_support_file_input_stream() {
    use std::io::Write;
    let mut file = NamedTempFile::new().expect("Failed to create temp file");
    let expected_content = "I'm a sample file.";
    write!(file.as_file_mut(), "{}", expected_content).expect("Failed to write to temp file");

    assert_success_with_args(
        "samples.io.fileinputstreamexample.FileInputStreamExample",
        &[&file.path().display().to_string()],
        expected_content,
    );
}

#[test]
fn should_support_file_input_stream_exceptions() {
    let (file_path, tmp_dir) = tmp_file("test.txt");
    let dir_path = tmp_dir.as_ref().display().to_string();
    {
        let mut file = File::create(&file_path).expect("Failed to open temp file");
        file.write_all(b"Sample content")
            .expect("Failed to write to temp file");
    }

    let msg = if cfg!(windows) {
        "Access is denied. (os error 5)"
    } else {
        "Is a directory"
    };
    let expected_stdout = format!(
        r#"S
openFile: java.io.FileNotFoundException: {dir_path} ({msg})
readByte: java.io.IOException: Stream Closed
readBytes: java.io.IOException: Stream Closed
readAllBytes: java.io.IOException: Stream Closed
"#
    );
    // the path of the temporary directory may be outside ASCII
    utils::assert_with_all_args(
        &utils::UTF8_OUTPUT,
        "samples.io.fileinputstreamthrowexample.FileInputStreamThrowExample",
        &[&file_path],
        &expected_stdout,
        "",
        Success,
        0,
        HashMap::default(),
    )
}

#[test]
fn should_support_jep512() {
    assert_success(
        "CompactSourceFilesExample",
        r#"James: 5
Bill: 4
Guy: 3
Alex: 4
Dan: 3
Gavin: 5
"#,
    );
}

#[test]
fn should_support_jep512_args() {
    assert_success_with_args(
        "CompactSourceFilesArgsExample",
        &["Monica", "Eve", "Jessica"],
        r#"Monica: 6
Eve: 3
Jessica: 7
"#,
    );
}

#[test]
fn should_create_temp_file_and_parse_xml() {
    assert_success(
        "samples.io.xmlstringtofileexample.XmlStringToFileExample",
        r#"Root element: person
Name: John
Age: 30
"#,
    );
}

#[test]
fn should_return_info_about_modules() {
    // java.base's module graph differs between JDK releases
    utils::assert_same_as_reference_jvm(
        &[],
        "samples.module.inspectmodule.InspectModule",
        Success,
    );
}

#[test]
fn should_support_locales() {
    utils::assert_success_with_utf8_output(
        "samples.locale.localemonthsexample.LocaleMonthsExample",
        "[січня, лютого, березня, квітня, травня, червня, липня, серпня, вересня, жовтня, листопада, грудня, ]\n",
    );
}

#[test]
fn should_enumerate_network_interfaces() {
    // The interfaces are the host's, so the reference JVM gives the expected output
    utils::assert_same_as_reference_jvm(
        &[],
        "samples.net.networkinterfaces.NetworkInterfacesExample",
        Success,
    );
}

#[test]
fn should_support_random_access_files() {
    let file = NamedTempFile::new().expect("Failed to create temp file");
    let expected_out = r#"=== RandomAccessFile example ===
RandomAccessFile length 41 bytes
intValue = 0xDEADBEEF
longValue = 0xFEEDFACE01020304
doubleValue = 3.141592653589793
stringValue = HelloMMap

=== Memory-mapped file example ===
intValue = 0xDEADBEEF
longValue = 0xFEEDFACE01020304
doubleValue = 3.141592653589793
stringValue = HelloMMap

=== Verify after mmap modification ===
intValue = 0xCAFEBABE
longValue = 0xC0DEBA5EDEADBEEF
doubleValue = 2.718281828459045
stringValue = Water boils at 100 °C

=== Hex Dump ===
0000: 00 00 CA FE BA BE 00 00 C0 DE BA 5E DE AD BE EF  ...........^....
0010: 00 00 40 05 BF 0A 8B 14 57 69 00 00 00 00 00 16  ..@.....Wi......
0020: 57 61 74 65 72 20 62 6F 69 6C 73 20 61 74 20 31  Water boils at 1
0030: 30 30 20 C2 B0 43 00 00 00 00 00 00 00 00 00 00  00 ..C..........
"#;
    // printf formats the doubles in the default locale
    utils::assert_with_all_args(
        &[utils::US_LOCALE, utils::UTF8_OUTPUT].concat(),
        "samples.io.randomaccessfilevsmmapexample.RandomAccessFileVsMMapExample",
        &[&file.path().display().to_string()],
        expected_out,
        "",
        Success,
        0,
        HashMap::default(),
    );
}

#[test]
fn should_support_arrays_to_string() {
    utils::assert_success_with_utf8_output(
        "samples.arrays.tostringexample.ArrayToStringExample",
        r#"[-128, -1, 0, 1, 127]
[true, false, true, true, false]
[-17000, -2000, 0, 2000, 17000]
[A, r, r, a, y, Ї, ⅒]
[-2000000000, -1, 0, 1, 2000000000]
[-9000000000000000000, -1, 0, 1, 9000000000000000000]
[3.14, 2.71, 1.41, 1.73]
[3.141592653589793, 2.71, 1.41, 1.73]
[Hello, Array, to, String, Example]
[[Hello, Array], [to, String], [Example, 2D]]
[to, String]
"#,
    );
}

#[test]
fn should_support_locales_advanced_slowtest() {
    // display names are in the language of the default locale
    utils::assert_with_all_args(
        &[utils::US_LOCALE, utils::UTF8_OUTPUT].concat(),
        "samples.locale.showlocale.ShowLocale",
        &[],
        r#"--- Locale: ja_JP ---
Language:           'ja'
Country:            'JP'
Variant:            ''
Script:             ''
Display Language:   'Japanese'
Display Country:    'Japan'
Display Name:       'Japanese (Japan)'
Display Variant:    ''
Display Script:     ''
ISO3 Language:      'jpn'
ISO3 Country:       'JPN'
Number Format:   1,234,567.89
Currency Format: ￥1,234,568
Date Format:     1991年8月24日土曜日

--- Locale: uk_UA ---
Language:           'uk'
Country:            'UA'
Variant:            ''
Script:             ''
Display Language:   'Ukrainian'
Display Country:    'Ukraine'
Display Name:       'Ukrainian (Ukraine)'
Display Variant:    ''
Display Script:     ''
ISO3 Language:      'ukr'
ISO3 Country:       'UKR'
Number Format:   1 234 567,89
Currency Format: 1 234 567,89 ₴
Date Format:     субота, 24 серпня 1991 р.

--- Locale: es_MX ---
Language:           'es'
Country:            'MX'
Variant:            ''
Script:             ''
Display Language:   'Spanish'
Display Country:    'Mexico'
Display Name:       'Spanish (Mexico)'
Display Variant:    ''
Display Script:     ''
ISO3 Language:      'spa'
ISO3 Country:       'MEX'
Number Format:   1,234,567.89
Currency Format: $1,234,567.89
Date Format:     sábado, 24 de agosto de 1991

"#,
        "",
        Success,
        0,
        HashMap::default(),
    );
}

#[test]
fn should_print_error_and_exit_if_no_main_method() {
    assert_failure(
        "samples.nomainmethod.NoMainMethod",
        r#"Error: Main method not found in class samples.nomainmethod.NoMainMethod, please define the main method as:
   public static void main(String[] args)
or a JavaFX application class must extend javafx.application.Application
"#,
    );
}

#[test]
fn should_delete_file_on_exit() {
    let temp_dir_path = env::temp_dir();
    let file_name = format!("delete_on_exit_{}.txt", rand::random::<u64>());
    let file_path = Path::new(&temp_dir_path).join(file_name);
    let expected_content = "tru-la-la-la!";
    {
        let mut file =
            File::create_new(&file_path).expect("Failed to create file for DeleteOnExitDemo test");
        write!(file, "{expected_content}")
            .expect("Failed to write to file for DeleteOnExitDemo test");
    }

    assert_success_with_args(
        "samples.io.file.deleteonexitdemo.DeleteOnExitDemo",
        &[file_path.to_str().unwrap()],
        expected_content,
    );

    assert!(
        !file_path.exists(),
        "File {} was not deleted on exit",
        file_path.display()
    );
}

#[cfg(not(windows))]
#[rstest]
#[case::success(0, ExecutionResult::Success, 0)]
#[case::failure(1, ExecutionResult::Failure, 1)]
#[case::failure(2, ExecutionResult::Failure, 2)]
#[case::failure(3, ExecutionResult::Failure, 3)]
#[case::failure(123456789, ExecutionResult::Failure, 21)]
#[case::failure(-2, ExecutionResult::Failure, 254)]
fn should_exit_with_given_code(
    #[case] given_exit_code: i32,
    #[case] result: ExecutionResult,
    #[case] expected_exit_code: i32,
) {
    should_exit_with_given_code_impl(given_exit_code, result, expected_exit_code);
}

#[cfg(windows)]
#[rstest]
#[case::success(0, ExecutionResult::Success, 0)]
#[case::failure(1, ExecutionResult::Failure, 1)]
#[case::failure(2, ExecutionResult::Failure, 2)]
#[case::failure(3, ExecutionResult::Failure, 3)]
#[case::failure(123456789, ExecutionResult::Failure, 123456789)]
#[case::failure(-2, ExecutionResult::Failure, -2)]
fn should_exit_with_given_code(
    #[case] given_exit_code: i32,
    #[case] result: ExecutionResult,
    #[case] expected_exit_code: i32,
) {
    should_exit_with_given_code_impl(given_exit_code, result, expected_exit_code);
}

fn should_exit_with_given_code_impl(
    given_exit_code: i32,
    result: ExecutionResult,
    expected_exit_code: i32,
) {
    utils::assert_with_all_args(
        &[],
        "samples.shutdown.exitwithcodedemo.ExitWithCodeDemo",
        &[&given_exit_code.to_string()],
        &format!("Exiting with code: {given_exit_code}"),
        "",
        result,
        expected_exit_code,
        HashMap::default(),
    );
}

#[test]
fn should_handle_non_valid_cesu8() {
    utils::assert_success_with_utf8_output(
        "samples.javacore.strings.nonvalidcesu8.NonValidCESU8",
        "value: a??💔?b\n",
    );
}

#[test]
fn should_print_info_about_classloaders() {
    assert_success(
        "samples.loader.appclassloaderdemo.AppClassLoaderDemo",
        r#"Application ClassLoader: app
Parent of Application ClassLoader: platform
Parent of Platform ClassLoader (Bootstrap): null
LoadMe1 class has been initialized!
Loaded class: samples.loader.appclassloaderdemo.LoadMe1 by app
Loaded class: java.lang.String by null
Loaded class: samples.loader.appclassloaderdemo.LoadMe2 by app
Class: samples.loader.appclassloaderdemo.LoadMe1
  loader hierarchy = jdk.internal.loader.ClassLoaders$AppClassLoader -> jdk.internal.loader.ClassLoaders$PlatformClassLoader -> Bootstrap
  loader name = app
  module        = null
Class: samples.loader.appclassloaderdemo.LoadMe2
  loader hierarchy = jdk.internal.loader.ClassLoaders$AppClassLoader -> jdk.internal.loader.ClassLoaders$PlatformClassLoader -> Bootstrap
  loader name = app
  module        = null
Class: samples.loader.appclassloaderdemo.LoadMe3
  loader hierarchy = jdk.internal.loader.ClassLoaders$AppClassLoader -> jdk.internal.loader.ClassLoaders$PlatformClassLoader -> Bootstrap
  loader name = app
  module        = null
Class: java.lang.String
  loader hierarchy = Bootstrap
  module        = java.base
Class object obtained: samples.loader.appclassloaderdemo.LoadMe4
LoadMe4 class has been initialized!
LoadMe4 instance constructed
Hello from LoadMe4!
"#,
    );
}

#[test]
fn should_load_native_library_and_call_native_method_slowtest() {
    let null = "\0";
    let lib_dir_path = format!("-Djava.library.path={}", env!("JNI_TEST_LIB_PATH"));
    utils::assert_with_all_args(
        &[
            &lib_dir_path,
            // printf formats the doubles in the default locale
            utils::US_LOCALE[0],
            utils::US_LOCALE[1],
            utils::UTF8_OUTPUT[0],
            utils::UTF8_OUTPUT[1],
            // "--enable-native-access=ALL-UNNAMED", /* suppress warning */ todo implement and uncomment
        ],
        "samples.javacore.loadlibrary.example.LoadLibraryExample",
        &[],
        &format!(
            r#"byte sum(-128, 28) = -100
int sum(40, 2) = 42
long sum(-999999999999999, 1000000000) = -999998999999999
double multiply(3.500000, 2.000000) = 7.000000
isPositive(-5) = false
arraySum = 10
Hello, Hi éA{null}𝄞💅☕️!
Message from Java: Hello from Java
Float value is: 3.1415
int sumInstance(40, 2) = 42
JNI version: 0x00180000

=== GetStringLength ===
Length of 'Hello, JNI 💅☕️!' is 16
Length of '[1, 2, 3]' is 0

=== NewString ===
Result of newString with input [H, e, l, l, o, ,,  , J, N, I,  , ?, ?, !]: Hello, JNI 💅!

=== GetStringChars ===
Result of GetStringChars with input 'Hello, JNI 💅☕️!': [72, 101, 108, 108, 111, 44, 32, 74, 78, 73, 32, 55357, 56453, 9749, 65039, 33]
Result of GetStringChars with input 'abc': [97, 98, 99]

=== NewStringUTF ===
Result of newStringUTF: Hello from Rust! 💅☕️

=== GetStringUTFLengthAsLong ===
Length of 'éA{null}𝄞': utfLengthLong=11, utfLengthInt=11 charsLength=5
Length of 'éabc': utfLengthLong=5, utfLengthInt=5 charsLength=4

=== GetStringUTFChars ===
Result of GetStringUTFChars with input 'A{null}𝄞': 'A{null}𝄞'
Result of GetStringUTFChars with input 'abc': 'abc'

=== GetStringRegion ===
Result of GetStringRegion('Hello, JNI 💅☕️!', 0, 5): [72, 101, 108, 108, 111]
Result of GetStringRegion('Hello, JNI 💅☕️!', 7, 3): [74, 78, 73]
Result of GetStringRegion('Hello, JNI 💅☕️!', 10, 6): [32, 55357, 56453, 9749, 65039, 33]

=== GetStringUTFRegion ===
Result of GetStringUTFRegion('Hello, JNI 💅☕️!', 0, 5): 'Hello'
Result of GetStringUTFRegion('Hello, JNI 💅☕️!', 7, 3): 'JNI'
Result of GetStringUTFRegion('Hello, JNI 💅☕️!', 11, 2): '💅'
Result of GetStringUTFRegion('Hello, JNI 💅☕️!', 13, 1): '☕'
Result of GetStringUTFRegion('Hello, JNI 💅☕️!', 11, 4): '💅☕️'
Raw bytes of GetStringUTFRegion('Hello, JNI 💅☕️!', 11, 1): [237, 160, 189]
Raw bytes of GetStringUTFRegion('Hello, JNI 💅☕️!', 12, 1): [237, 178, 133]

=== GetStringCritical ===
Result of GetStringCritical with input 'Hello, JNI 💅☕️!': [72, 101, 108, 108, 111, 44, 32, 74, 78, 73, 32, 55357, 56453, 9749, 65039, 33]
Result of GetStringCritical with input 'abc': [97, 98, 99]

=== GetStringCriticalAndRelease ===
Result of GetStringCriticalAndRelease with input 'A{null}𝄞💅☕️': 'A{null}𝄞💅☕️'

=== GetArrayLength ===
Length of array [1, 2, 3, 4, 5] is 5
Length of array [one, two, three] is 3
Length of 'Not an array' is 0

=== NewObjectArray ===
Created String array: [Hi, Hi, Hi, Hi, Hi]
Created null String array: [null, null, null, null, null]
Created String 2D array: [[Hi], [Hi], [Hi], [Hi], [Hi]]
Created int 2D array: [[10, 20, 30], [10, 20, 30], [10, 20, 30]]

=== GetObjectArrayElement ===
Element at index 1 of [one, two, three] is 'two'
Element at index 0 of [[a, b], [c, d]] is '[a, b]'

=== SetObjectArrayElement ===
Array after modification '[one, twenty, three]'
Array after setting null '[null, twenty, three]'
2D Array after modification '[[x, y], [c, d]]'

=== New<PrimitiveType>Array ===
Created boolean array: [false, false, false]
Created byte array: [0, 0, 0]
Created char array: [{null}, {null}, {null}]
Created short array: [0, 0, 0]
Created int array: [0, 0, 0]
Created long array: [0, 0, 0]
Created float array: [0.0, 0.0, 0.0]
Created double array: [0.0, 0.0, 0.0]

=== Get<PrimitiveType>ArrayElements and Release<PrimitiveType>ArrayElements ===
Boolean array before modification: [true, false, false]
JNI: Java_samples_javacore_loadlibrary_example_ArrayOperationsDemo_GetAndReleaseBooleanArrayDemo: value=[true, false, false], is_copy=true
Boolean array after modification: [false, false, true]
Byte array before modification: [-128, 1, 127]
JNI: Java_samples_javacore_loadlibrary_example_ArrayOperationsDemo_GetAndReleaseByteArrayDemo: value=[-128, 1, 127], is_copy=true
Byte array after modification: [127, 1, -128]
Char array before modification: [Ї, A, ☠]
JNI: Java_samples_javacore_loadlibrary_example_ArrayOperationsDemo_GetAndReleaseCharArrayDemo: value=[1031, 65, 9760], is_copy=true
Char array after modification: [☠, A, Ї]
Short array before modification: [-32768, 1337, 32767]
JNI: Java_samples_javacore_loadlibrary_example_ArrayOperationsDemo_GetAndReleaseShortArrayDemo: value=[-32768, 1337, 32767], is_copy=true
Short array after modification: [32767, 1337, -32768]
Int array before modification: [-2000000000, 1337, 2000000000]
JNI: Java_samples_javacore_loadlibrary_example_ArrayOperationsDemo_GetAndReleaseIntArrayDemo: value=[-2000000000, 1337, 2000000000], is_copy=true
Int array after modification: [2000000000, 1337, -2000000000]
Long array before modification: [-9000000000000000000, 1337, 9000000000000000000]
JNI: Java_samples_javacore_loadlibrary_example_ArrayOperationsDemo_GetAndReleaseLongArrayDemo: value=[-9000000000000000000, 1337, 9000000000000000000], is_copy=true
Long array after modification: [9000000000000000000, 1337, -9000000000000000000]
Float array before modification: [3.14, 2.71, 1.41]
JNI: Java_samples_javacore_loadlibrary_example_ArrayOperationsDemo_GetAndReleaseFloatArrayDemo: value=[3.14, 2.71, 1.41], is_copy=true
Float array after modification: [1.41, 2.71, 3.14]
Double array before modification: [3.141592653589793, 2.71, 1.41]
JNI: Java_samples_javacore_loadlibrary_example_ArrayOperationsDemo_GetAndReleaseDoubleArrayDemo: value=[3.141592653589793, 2.71, 1.41], is_copy=true
Double array after modification: [1.41, 2.71, 3.141592653589793]

=== Get<PrimitiveType>ArrayRegion and Set<PrimitiveType>ArrayRegion ===
Boolean array after setting: [false, false, true, true, true, false]
Got boolean array region: [false, true, true, true]
Byte array after setting: [0, 0, -128, 1, 127, 0]
Got byte array region: [0, -128, 1, 127]
Char array after setting: [A, B, Ї, X, ☠, F]
Got char array region: [B, Ї, X, ☠]
Short array after setting: [0, 0, -32768, 1337, 32767, 0]
Got short array region: [0, -32768, 1337, 32767]
Int array after setting: [0, 0, -2000000000, 1337, 2000000000, 0]
Got int array region: [0, -2000000000, 1337, 2000000000]
Long array after setting: [0, 0, -9000000000000000000, 1337, 9000000000000000000, 0]
Got long array region: [0, -9000000000000000000, 1337, 9000000000000000000]
Float array after setting: [0.0, 0.0, 3.14, 2.71, 1.41, 0.0]
Got float array region: [0.0, 3.14, 2.71, 1.41]
Double array after setting: [0.0, 0.0, 3.141592653589793, 2.71, 1.41, 0.0]
Got double array region: [0.0, 3.141592653589793, 2.71, 1.41]

=== Static Field Demo ===
staticObjectField: current value=unknown
staticObjectField: new value=I'm a brand new
staticBooleanField: current value=false
staticBooleanField: new value=true
staticByteField: current value=127
staticByteField: new value=-128
staticCharField: current value=65
staticCharField: new value=Ї
staticShortField: current value=1337
staticShortField: new value=-32768
staticIntField: current value=42
staticIntField: new value=-2000000000
staticLongField: current value=9000000000000000000
staticLongField: new value=-9000000000000000000
staticFloatField: current value=3.14
staticFloatField: new value=2.710000
staticDoubleField: current value=3.141592653589793
staticDoubleField: new value=2.7182818284590450

=== Object Operations Demo ===
Class of object 'Hello, JNI 💅☕️!' is java.lang.String
Class of object '42' is java.lang.Integer
Class of object '[one, two, three]' is java.util.ImmutableCollections$ListN
Class of array object '[1, 2, 3]' is [I

=== Object Field Demo ===
objectStringField: current value=unknown
objectStringField: new value=I'm a brand new
objectBooleanField: current value=false
objectBooleanField: new value=true
objectByteField: current value=127
objectByteField: new value=-128
objectCharField: current value=65
objectCharField: new value=Ї
objectShortField: current value=1337
objectShortField: new value=-32768
objectIntField: current value=42
objectIntField: new value=-2000000000
objectLongField: current value=9000000000000000000
objectLongField: new value=-9000000000000000000
objectFloatField: current value=3.14
objectFloatField: new value=2.710000
objectDoubleField: current value=3.141592653589793
objectDoubleField: new value=2.7182818284590450

=== Static Methods Demo ===
objectMethodToCall called with true, -128, Ї, -32768, -2000000000, -9000000000000000000, 3.140000104904, 3.141592653590, Hi
StaticObjectMethodDemo -> I'm a result from Java!
booleanMethodToCall called with true, -128, Ї, -32768, -2000000000, -9000000000000000000, 3.140000104904, 3.141592653590, Hi
StaticBooleanMethodDemo -> true
byteMethodToCall called with true, -128, Ї, -32768, -2000000000, -9000000000000000000, 3.140000104904, 3.141592653590, Hi
StaticByteMethodDemo -> -128
charMethodToCall called with true, -128, Ї, -32768, -2000000000, -9000000000000000000, 3.140000104904, 3.141592653590, Hi
StaticCharMethodDemo -> Ї
shortMethodToCall called with true, -128, Ї, -32768, -2000000000, -9000000000000000000, 3.140000104904, 3.141592653590, Hi
StaticShortMethodDemo -> -32768
intMethodToCall called with true, -128, Ї, -32768, -2000000000, -9000000000000000000, 3.140000104904, 3.141592653590, Hi
StaticIntMethodDemo -> -2000000000
longMethodToCall called with true, -128, Ї, -32768, -2000000000, -9000000000000000000, 3.140000104904, 3.141592653590, Hi
StaticLongMethodDemo -> -9000000000000000000
floatMethodToCall called with true, -128, Ї, -32768, -2000000000, -9000000000000000000, 3.140000104904, 3.141592653590, Hi
StaticFloatMethodDemo -> 2.710000
doubleMethodToCall called with true, -128, Ї, -32768, -2000000000, -9000000000000000000, 3.140000104904, 3.141592653590, Hi
StaticDoubleMethodDemo -> 2.718282
voidMethodToCall called with true, -128, Ї, -32768, -2000000000, -9000000000000000000, 3.140000104904, 3.141592653590, Hi
BaseStatic.method called

=== Static Methods Exception Demo ===
objectMethodToCallThrowing called with true, -128, Ї, -32768, -2000000000, -9000000000000000000, 3.140000104904, 3.141592653590, Hi
StaticObjectMethodDemo caught - java.lang.RuntimeException: exception from objectMethodToCallThrowing
booleanMethodToCallThrowing called with true, -128, Ї, -32768, -2000000000, -9000000000000000000, 3.140000104904, 3.141592653590, Hi
StaticBooleanMethodDemo caught - java.lang.NullPointerException: exception from booleanMethodToCallThrowing
byteMethodToCallThrowing called with true, -128, Ї, -32768, -2000000000, -9000000000000000000, 3.140000104904, 3.141592653590, Hi
StaticByteMethodDemo caught - java.lang.IllegalArgumentException: exception from byteMethodToCallThrowing
charMethodToCallThrowing called with true, -128, Ї, -32768, -2000000000, -9000000000000000000, 3.140000104904, 3.141592653590, Hi
StaticCharMethodDemo caught - java.lang.UnsupportedOperationException: exception from charMethodToCallThrowing
shortMethodToCallThrowing called with true, -128, Ї, -32768, -2000000000, -9000000000000000000, 3.140000104904, 3.141592653590, Hi
StaticShortMethodDemo caught - java.io.IOException: exception from shortMethodToCallThrowing
intMethodToCallThrowing called with true, -128, Ї, -32768, -2000000000, -9000000000000000000, 3.140000104904, 3.141592653590, Hi
StaticIntMethodDemo caught - java.io.FileNotFoundException: exception from intMethodToCallThrowing
longMethodToCallThrowing called with true, -128, Ї, -32768, -2000000000, -9000000000000000000, 3.140000104904, 3.141592653590, Hi
StaticLongMethodDemo caught - java.sql.SQLException: exception from longMethodToCallThrowing
floatMethodToCallThrowing called with true, -128, Ї, -32768, -2000000000, -9000000000000000000, 3.140000104904, 3.141592653590, Hi
StaticFloatMethodDemo caught - java.lang.RuntimeException: exception from floatMethodToCallThrowing
doubleMethodToCallThrowing called with true, -128, Ї, -32768, -2000000000, -9000000000000000000, 3.140000104904, 3.141592653590, Hi
StaticDoubleMethodDemo caught - java.lang.RuntimeException: exception from doubleMethodToCallThrowing
voidMethodToCallThrowing called with true, -128, Ї, -32768, -2000000000, -9000000000000000000, 3.140000104904, 3.141592653590, Hi
StaticVoidMethodDemo caught - java.lang.RuntimeException: exception from voidMethodToCallThrowing

=== Instance Methods Demo ===
instanceObjectMethodToCall called with true, -128, Ї, -32768, -2000000000, -9000000000000000000, 3.140000104904, 3.141592653590, Hi
InstanceObjectMethodDemo -> I'm a result from Java!
instanceBooleanMethodToCall called with true, -128, Ї, -32768, -2000000000, -9000000000000000000, 3.140000104904, 3.141592653590, Hi
InstanceBooleanMethodDemo -> true
instanceByteMethodToCall called with true, -128, Ї, -32768, -2000000000, -9000000000000000000, 3.140000104904, 3.141592653590, Hi
InstanceByteMethodDemo -> -128
instanceCharMethodToCall called with true, -128, Ї, -32768, -2000000000, -9000000000000000000, 3.140000104904, 3.141592653590, Hi
InstanceCharMethodDemo -> Ї
instanceShortMethodToCall called with true, -128, Ї, -32768, -2000000000, -9000000000000000000, 3.140000104904, 3.141592653590, Hi
InstanceShortMethodDemo -> -32768
instanceIntMethodToCall called with true, -128, Ї, -32768, -2000000000, -9000000000000000000, 3.140000104904, 3.141592653590, Hi
InstanceIntMethodDemo -> -2000000000
instanceLongMethodToCall called with true, -128, Ї, -32768, -2000000000, -9000000000000000000, 3.140000104904, 3.141592653590, Hi
InstanceLongMethodDemo -> -9000000000000000000
instanceFloatMethodToCall called with true, -128, Ї, -32768, -2000000000, -9000000000000000000, 3.140000104904, 3.141592653590, Hi
InstanceFloatMethodDemo -> 2.710000
instanceDoubleMethodToCall called with true, -128, Ї, -32768, -2000000000, -9000000000000000000, 3.140000104904, 3.141592653590, Hi
InstanceDoubleMethodDemo -> 2.718282
instanceVoidMethodToCall called with true, -128, Ї, -32768, -2000000000, -9000000000000000000, 3.140000104904, 3.141592653590, Hi

=== Instance Methods Exception Demo ===
instanceObjectMethodToCallThrowing called with true, -128, Ї, -32768, -2000000000, -9000000000000000000, 3.140000104904, 3.141592653590, Hi
InstanceObjectMethodDemo caught: exception from instanceObjectMethodToCallThrowing
instanceBooleanMethodToCallThrowing called with true, -128, Ї, -32768, -2000000000, -9000000000000000000, 3.140000104904, 3.141592653590, Hi
InstanceBooleanMethodDemo caught: exception from instanceBooleanMethodToCallThrowing
instanceByteMethodToCallThrowing called with true, -128, Ї, -32768, -2000000000, -9000000000000000000, 3.140000104904, 3.141592653590, Hi
InstanceByteMethodDemo caught: exception from instanceByteMethodToCallThrowing
instanceCharMethodToCallThrowing called with true, -128, Ї, -32768, -2000000000, -9000000000000000000, 3.140000104904, 3.141592653590, Hi
InstanceCharMethodDemo caught: exception from instanceCharMethodToCallThrowing
instanceShortMethodToCallThrowing called with true, -128, Ї, -32768, -2000000000, -9000000000000000000, 3.140000104904, 3.141592653590, Hi
InstanceShortMethodDemo caught: exception from instanceShortMethodToCallThrowing
instanceIntMethodToCallThrowing called with true, -128, Ї, -32768, -2000000000, -9000000000000000000, 3.140000104904, 3.141592653590, Hi
InstanceIntMethodDemo caught: exception from instanceIntMethodToCallThrowing
instanceLongMethodToCallThrowing called with true, -128, Ї, -32768, -2000000000, -9000000000000000000, 3.140000104904, 3.141592653590, Hi
InstanceLongMethodDemo caught: exception from instanceLongMethodToCallThrowing
instanceFloatMethodToCallThrowing called with true, -128, Ї, -32768, -2000000000, -9000000000000000000, 3.140000104904, 3.141592653590, Hi
InstanceFloatMethodDemo caught: exception from instanceFloatMethodToCallThrowing
instanceDoubleMethodToCallThrowing called with true, -128, Ї, -32768, -2000000000, -9000000000000000000, 3.140000104904, 3.141592653590, Hi
InstanceDoubleMethodDemo caught: exception from instanceDoubleMethodToCallThrowing
instanceVoidMethodToCallThrowing called with true, -128, Ї, -32768, -2000000000, -9000000000000000000, 3.140000104904, 3.141592653590, Hi
InstanceVoidMethodDemo caught: exception from instanceVoidMethodToCallThrowing

=== Virtual Dispatch Demo ===
CallViaInterface: woof!
CallViaAbstractClass: woof!
CallViaParentClass: bark!

=== Virtual Dispatch Exception Demo ===
CallViaInterface[speakThrowing] caught: exception from Puppy.speakThrowing
CallViaAbstractClass[speakThrowing] caught: exception from Puppy.speakThrowing
CallViaParentClass[soundThrowing] caught: exception from Puppy.soundThrowing

=== Non-Virtual Dispatch Demo ===
CallNonVirtualViaParentClass: generic sound
NonVirtualBase.nonVirtualObjectMethodToCall called with true, -128, Ї, -32768, -2000000000, -9000000000000000000, 3.140000104904, 3.141592653590, Hi
NonVirtualObjectMethodDemo -> Hello
NonVirtualBase.nonVirtualBooleanMethodToCall called with true, -128, Ї, -32768, -2000000000, -9000000000000000000, 3.140000104904, 3.141592653590, Hi
NonVirtualBooleanMethodDemo -> true
NonVirtualBase.nonVirtualByteMethodToCall called with true, -128, Ї, -32768, -2000000000, -9000000000000000000, 3.140000104904, 3.141592653590, Hi
NonVirtualByteMethodDemo -> -128
NonVirtualBase.nonVirtualCharMethodToCall called with true, -128, Ї, -32768, -2000000000, -9000000000000000000, 3.140000104904, 3.141592653590, Hi
NonVirtualCharMethodDemo -> Ї
NonVirtualBase.nonVirtualShortMethodToCall called with true, -128, Ї, -32768, -2000000000, -9000000000000000000, 3.140000104904, 3.141592653590, Hi
NonVirtualShortMethodDemo -> -32768
NonVirtualBase.nonVirtualIntMethodToCall called with true, -128, Ї, -32768, -2000000000, -9000000000000000000, 3.140000104904, 3.141592653590, Hi
NonVirtualIntMethodDemo -> -2000000000
NonVirtualBase.nonVirtualLongMethodToCall called with true, -128, Ї, -32768, -2000000000, -9000000000000000000, 3.140000104904, 3.141592653590, Hi
NonVirtualLongMethodDemo -> -9000000000000000000
NonVirtualBase.nonVirtualFloatMethodToCall called with true, -128, Ї, -32768, -2000000000, -9000000000000000000, 3.140000104904, 3.141592653590, Hi
NonVirtualFloatMethodDemo -> 3.140000104904
NonVirtualBase.nonVirtualDoubleMethodToCall called with true, -128, Ї, -32768, -2000000000, -9000000000000000000, 3.140000104904, 3.141592653590, Hi
NonVirtualDoubleMethodDemo -> 3.141592653590
NonVirtualBase.nonVirtualVoidMethodToCall called with true, -128, Ї, -32768, -2000000000, -9000000000000000000, 3.140000104904, 3.141592653590, Hi

=== Non-Virtual Dispatch Exception Demo ===
NonVirtualBase.nonVirtualObjectMethodToCallThrowing called with true, -128, Ї, -32768, -2000000000, -9000000000000000000, 3.140000104904, 3.141592653590, Hi
NonVirtualObjectMethodDemo caught: exception from NonVirtualBase.nonVirtualObjectMethodToCallThrowing
NonVirtualBase.nonVirtualBooleanMethodToCallThrowing called with true, -128, Ї, -32768, -2000000000, -9000000000000000000, 3.140000104904, 3.141592653590, Hi
NonVirtualBooleanMethodDemo caught: exception from NonVirtualBase.nonVirtualBooleanMethodToCallThrowing
NonVirtualBase.nonVirtualByteMethodToCallThrowing called with true, -128, Ї, -32768, -2000000000, -9000000000000000000, 3.140000104904, 3.141592653590, Hi
NonVirtualByteMethodDemo caught: exception from NonVirtualBase.nonVirtualByteMethodToCallThrowing
NonVirtualBase.nonVirtualCharMethodToCallThrowing called with true, -128, Ї, -32768, -2000000000, -9000000000000000000, 3.140000104904, 3.141592653590, Hi
NonVirtualCharMethodDemo caught: exception from NonVirtualBase.nonVirtualCharMethodToCallThrowing
NonVirtualBase.nonVirtualShortMethodToCallThrowing called with true, -128, Ї, -32768, -2000000000, -9000000000000000000, 3.140000104904, 3.141592653590, Hi
NonVirtualShortMethodDemo caught: exception from NonVirtualBase.nonVirtualShortMethodToCallThrowing
NonVirtualBase.nonVirtualIntMethodToCallThrowing called with true, -128, Ї, -32768, -2000000000, -9000000000000000000, 3.140000104904, 3.141592653590, Hi
NonVirtualIntMethodDemo caught: exception from NonVirtualBase.nonVirtualIntMethodToCallThrowing
NonVirtualBase.nonVirtualLongMethodToCallThrowing called with true, -128, Ї, -32768, -2000000000, -9000000000000000000, 3.140000104904, 3.141592653590, Hi
NonVirtualLongMethodDemo caught: exception from NonVirtualBase.nonVirtualLongMethodToCallThrowing
NonVirtualBase.nonVirtualFloatMethodToCallThrowing called with true, -128, Ї, -32768, -2000000000, -9000000000000000000, 3.140000104904, 3.141592653590, Hi
NonVirtualFloatMethodDemo caught: exception from NonVirtualBase.nonVirtualFloatMethodToCallThrowing
NonVirtualBase.nonVirtualDoubleMethodToCallThrowing called with true, -128, Ї, -32768, -2000000000, -9000000000000000000, 3.140000104904, 3.141592653590, Hi
NonVirtualDoubleMethodDemo caught: exception from NonVirtualBase.nonVirtualDoubleMethodToCallThrowing
NonVirtualBase.nonVirtualVoidMethodToCallThrowing called with true, -128, Ї, -32768, -2000000000, -9000000000000000000, 3.140000104904, 3.141592653590, Hi
NonVirtualVoidMethodDemo caught: exception from NonVirtualBase.nonVirtualVoidMethodToCallThrowing

=== Exception Demo ===

--- Throw ---
Throw(RuntimeException) caught - java.lang.RuntimeException: thrown via JNI Throw
Throw(FileNotFoundException) caught - java.io.FileNotFoundException: state from JNI Throw
new IllegalStateException(...), new IllegalArgumentException(...) caught - java.lang.IllegalArgumentException: second exception from JNI ThrowTwo

--- ThrowNew ---
ThrowNew(IllegalArgumentException, msg) caught - java.lang.IllegalArgumentException: thrown via JNI ThrowNew
ThrowNew(NullPointerException, null) caught - java.lang.NullPointerException
ThrowNew(OutOfMemoryError, empty) caught - java.lang.OutOfMemoryError: ouch
ThrowNewTwo(IllegalStateException.class, IOException.class) caught - java.io.IOException

--- ExceptionCheck / ExceptionOccurred / ExceptionClear ---
checkBefore=true, occurred=[java.lang.IllegalStateException: from throwingCallback], checkAfter=false

--- ExceptionDescribe ---
described, checkBefore=true, checkAfter=false
"#
        ),
        r#"WARNING: A restricted method in java.lang.System has been called
WARNING: java.lang.System::loadLibrary has been called by samples.javacore.loadlibrary.example.LoadLibraryExample in an unnamed module
WARNING: Use --enable-native-access=ALL-UNNAMED to avoid a warning for callers in this module
WARNING: Restricted methods will be blocked in a future release unless native access is enabled

Exception in thread "main" java.lang.IllegalStateException: from throwingCallback
	at samples.javacore.loadlibrary.example.ExceptionDemo.throwingCallback(LoadLibraryExample.java:1521)
	at samples.javacore.loadlibrary.example.ExceptionDemo.DescribeAndClearDemo(Native Method)
	at samples.javacore.loadlibrary.example.ExceptionDemo.DescribeAndClearDemoCase(LoadLibraryExample.java:1514)
	at samples.javacore.loadlibrary.example.ExceptionDemo.runDemo(LoadLibraryExample.java:1474)
	at samples.javacore.loadlibrary.example.LoadLibraryExample.main(LoadLibraryExample.java:104)
"#,
        Success,
        0,
        HashMap::default(),
    );
}

#[test]
fn should_zip_inflater_reset_method() {
    assert_success(
        "samples.zlib.inflaterresetdemo.InflaterResetDemo",
        r#"Read from first stream: AAAAAAAAAAAAAAAA
First stream partially processed
Second stream result size: 5000
"#,
    );
}

#[test]
fn should_compress_and_expand_streams() {
    // `Deflater` and `Inflater`: used again after a reset, from and to arrays and direct buffers,
    // each level and strategy, a dictionary, a flush, the checksums, and why a stream is wrong.
    // How small a stream gets is not compared, as it is not the same in each zlib
    utils::assert_same_as_reference_jvm(
        &[],
        "samples.zlib.compressionstreams.CompressionStreamsExample",
        ExecutionResult::Success,
    );
}

#[test]
fn should_read_and_write_a_zip_file_as_a_file_system() {
    // A ZIP file is made, changed and read through `FileSystems.newFileSystem`, and read again
    // as a `ZipFile`. The file system uses one `Deflater` for its files, and resets it
    utils::assert_same_as_reference_jvm(
        &[],
        "samples.zlib.zipfilesystem.ZipFileSystemExample",
        ExecutionResult::Success,
    );
}

#[test]
fn should_create_and_use_perf_counter() {
    assert_success(
        "samples.perf.userperfcounterexample.UserPerfCounterExample",
        r#"my.counter = 0
my.counter = 10
my.counter = 110
my.counter = 111
Created string: hello-perf
"#,
    );
}

#[test]
fn should_use_jar_from_classpath() {
    let test_jar_dir = "lib_jar/*";
    let current_dir = ".";

    let class_path_value = format!("{}{}{}", current_dir, get_path_separator(), test_jar_dir);

    utils::assert_with_all_args(
        &["-cp", &class_path_value],
        "samples.javacore.classpath.classpathdemo.ClasspathDemo",
        &[],
        r#"[A, B, B]
[B, A, B]
[B, B, A]
"#,
        "",
        Success,
        0,
        HashMap::default(),
    );
}

#[test]
fn should_run_jar() {
    utils::assert_with_all_args(
        &["-jar"],
        "app.jar",
        &[],
        r#"[A, B, B, C]
[A, B, C, B]
[A, C, B, B]
[B, A, B, C]
[B, A, C, B]
[B, B, A, C]
[B, B, C, A]
[B, C, A, B]
[B, C, B, A]
[C, A, B, B]
[C, B, A, B]
[C, B, B, A]
"#,
        "",
        Success,
        0,
        HashMap::default(),
    );
}

#[test]
fn should_use_proper_interface_static_field() {
    assert_success(
        "samples.staticfield.interfacehierarchy.StaticFieldFromSecondParentInterfaceExample",
        "42\n",
    );
}

#[test]
fn should_find_the_static_field_of_an_interface_that_a_class_implements() {
    // A read of a static field names the class that the source names, and the field is one of
    // an interface of that class: of the interface that it implements, of the interface above
    // that one, of its second interface, and of an interface of the class above it. A field of
    // the class above is found past an interface that has none. The read initializes the
    // interface that declares the field, and not the class that the read names.
    assert_success(
        "samples.staticfield.implementedinterface.StaticFieldOfImplementedInterfaceExample",
        "of its interface: 0\n\
         of the interface above its interface: cm\n\
         of its second interface: 4\n\
         of the interface of the class above: 6\n\
         of the interface above that: cm\n\
         of the class above, past an interface: 1\n\
         by its plain name: 0 and cm\n\
         one field: true true\n\
         reads the field of Loud by Quiet:\n  Loud is initialized\n\
         hello\n\
         makes a Quiet:\n  Quiet is initialized\n",
    );
}

#[test]
fn should_throw_no_such_field_and_method_error_from_jni() {
    let lib_dir_path = format!("-Djava.library.path={}", env!("JNI_TEST_LIB_PATH"));
    utils::assert_with_all_args(
        &[&lib_dir_path],
        "samples.javacore.loadlibrary.example.JniNoSuchIdDemo",
        &[],
        r#"=== GetFieldID: nonexistent field ===
Caught NoSuchFieldError: nonexistentField
=== GetStaticFieldID: nonexistent field ===
Caught NoSuchFieldError: nonexistentStaticField
=== GetMethodID: nonexistent method ===
Caught NoSuchMethodError: nonexistentMethod:()V
=== GetStaticMethodID: nonexistent method ===
Caught NoSuchMethodError: nonexistentStaticMethod:()V
=== GetMethodID: static method ===
Caught NoSuchMethodError: lookupNonexistentStaticMethodId:()V
=== GetStaticMethodID: instance method ===
Caught NoSuchMethodError: lookupNonexistentMethodId:()V
"#,
        r#"WARNING: A restricted method in java.lang.System has been called
WARNING: java.lang.System::loadLibrary has been called by samples.javacore.loadlibrary.example.JniNoSuchIdDemo in an unnamed module
WARNING: Use --enable-native-access=ALL-UNNAMED to avoid a warning for callers in this module
WARNING: Restricted methods will be blocked in a future release unless native access is enabled

"#,
        Success,
        0,
        HashMap::default(),
    );
}

#[test]
fn should_support_file_dispatcher_impl_native_methods() {
    assert_success(
        "samples.nio.filedispatcherimpl.filedispatcherimpldemo.FileDispatcherImplDemo",
        "Hello, this is a test file for InputStream and FileChannel.\n",
    );
}

#[test]
fn should_support_jni_class_operations() {
    let lib_dir_path = format!("-Djava.library.path={}", env!("JNI_TEST_LIB_PATH"));
    utils::assert_with_all_args(
        &[&lib_dir_path],
        "samples.javacore.loadlibrary.example.JniClassOperationsDemo",
        &[],
        r#"=== Testing FindClass with various class name formats ===
[OK] normal String -> class java.lang.String
[OK] object array -> class [Ljava.lang.String;
[OK] primitive array -> class [I
[OK] multi-dim array -> class [[Ljava.lang.String;
[FAIL] dot notation -> java.lang.NoClassDefFoundError: java.lang.String
[FAIL] primitive I -> java.lang.NoClassDefFoundError: I
[FAIL] primitive J -> java.lang.NoClassDefFoundError: J
[FAIL] primitive V -> java.lang.NoClassDefFoundError: V
[FAIL] object descriptor -> java.lang.NoClassDefFoundError: Ljava/lang/String;
[FAIL] void array -> java.lang.NoClassDefFoundError: [V
[FAIL] trailing array data -> java.lang.NoClassDefFoundError: [Igarbage
[FAIL] dotted object array -> java.lang.NoClassDefFoundError: [Ljava.lang.String;
[FAIL] primitive int -> java.lang.NoClassDefFoundError: int
[FAIL] primitive long -> java.lang.NoClassDefFoundError: long
[FAIL] primitive void -> java.lang.NoClassDefFoundError: void
[FAIL] non-existing -> java.lang.NoClassDefFoundError: this/class/DoesNotExist
[FAIL] broken descriptor -> java.lang.NoClassDefFoundError: Ljava/lang/String
=== Testing GetSuperclass with various classes ===
Super class of class java.lang.String is class java.lang.Object
Super class of class java.util.HashMap is class java.util.AbstractMap
Super class of interface java.lang.Runnable is null
Super class of class java.lang.Object is null
Super class of int is null
Super class of class [[B is class java.lang.Object
=== Testing IsAssignableFrom with various class combinations ===
class java.lang.Object is assignable from class java.lang.String: true
class java.lang.String is assignable from class java.lang.Object: false
class java.lang.Object is assignable from class java.util.HashMap: true
interface java.util.Map is assignable from class java.util.HashMap: true
class java.lang.Object is assignable from interface java.lang.Runnable: true
interface java.lang.Runnable is assignable from class java.lang.Object: false
int is assignable from int: true
long is assignable from int: false
"#,
        r#"WARNING: A restricted method in java.lang.System has been called
WARNING: java.lang.System::loadLibrary has been called by samples.javacore.loadlibrary.example.JniClassOperationsDemo in an unnamed module
WARNING: Use --enable-native-access=ALL-UNNAMED to avoid a warning for callers in this module
WARNING: Restricted methods will be blocked in a future release unless native access is enabled

"#,
        Success,
        0,
        HashMap::default(),
    );
}

#[test]
fn should_support_jni_is_same_object() {
    let lib_dir_path = format!("-Djava.library.path={}", env!("JNI_TEST_LIB_PATH"));
    utils::assert_with_all_args(
        &[&lib_dir_path],
        "samples.javacore.loadlibrary.objectops.JniIsSameObjectDemo",
        &[],
        r#"same reference=true
different references=false
two nulls=true
object and null=false
"#,
        r#"WARNING: A restricted method in java.lang.System has been called
WARNING: java.lang.System::loadLibrary has been called by samples.javacore.loadlibrary.objectops.JniIsSameObjectDemo in an unnamed module
WARNING: Use --enable-native-access=ALL-UNNAMED to avoid a warning for callers in this module
WARNING: Restricted methods will be blocked in a future release unless native access is enabled

"#,
        Success,
        0,
        HashMap::default(),
    );
}

#[test]
fn should_throw_for_invalid_jni_array_allocation() {
    let lib_dir_path = format!("-Djava.library.path={}", env!("JNI_TEST_LIB_PATH"));
    utils::assert_with_all_args(
        &[&lib_dir_path],
        "samples.javacore.loadlibrary.arrayops.JniArrayAllocationDemo",
        &[],
        r#"NewObjectArray(String, 2) -> [Ljava.lang.String;
NewObjectArray(String, -1) -> null, pending java.lang.NegativeArraySizeException: -1
NewIntArray(3) -> [I
NewIntArray(-5) -> null, pending java.lang.NegativeArraySizeException: -5
NewObjectArray(null, 1) -> null, pending java.lang.NullPointerException: Element class is null
null component caught: Element class is null
"#,
        r#"WARNING: A restricted method in java.lang.System has been called
WARNING: java.lang.System::loadLibrary has been called by samples.javacore.loadlibrary.arrayops.JniArrayAllocationDemo in an unnamed module
WARNING: Use --enable-native-access=ALL-UNNAMED to avoid a warning for callers in this module
WARNING: Restricted methods will be blocked in a future release unless native access is enabled

"#,
        Success,
        0,
        HashMap::default(),
    );
}

#[test]
fn should_support_jni_get_module() {
    let lib_dir_path = format!("-Djava.library.path={}", env!("JNI_TEST_LIB_PATH"));
    utils::assert_with_all_args(
        &[&lib_dir_path],
        "samples.javacore.loadlibrary.classops.JniGetModuleDemo",
        &[],
        r#"java.lang.String=java.base sameAsJava=true
int=java.base sameAsJava=true
[I=java.base sameAsJava=true
[Ljava.lang.String;=java.base sameAsJava=true
[[Ljava.lang.String;=java.base sameAsJava=true
[Lsamples.javacore.loadlibrary.classops.JniGetModuleDemo;=null sameAsJava=true
samples.javacore.loadlibrary.classops.JniGetModuleDemo=null sameAsJava=true
"#,
        r#"WARNING: A restricted method in java.lang.System has been called
WARNING: java.lang.System::loadLibrary has been called by samples.javacore.loadlibrary.classops.JniGetModuleDemo in an unnamed module
WARNING: Use --enable-native-access=ALL-UNNAMED to avoid a warning for callers in this module
WARNING: Restricted methods will be blocked in a future release unless native access is enabled

"#,
        Success,
        0,
        HashMap::default(),
    );
}

#[test]
fn should_support_jni_alloc_object_without_constructor() {
    let lib_dir_path = format!("-Djava.library.path={}", env!("JNI_TEST_LIB_PATH"));
    utils::assert_with_all_args(
        &[&lib_dir_path],
        "samples.javacore.loadlibrary.objectops.JniAllocObjectDemo",
        &[],
        r#"value=0 inherited=0 name=null
constructor calls=0
initialized before=false
initialized after=true
abstract -> java.lang.InstantiationException: samples.javacore.loadlibrary.objectops.AbstractSample
interface -> java.lang.InstantiationException: java.lang.Runnable
primitive -> java.lang.InstantiationException: int
array -> java.lang.InstantiationException: [I
Class -> java.lang.IllegalAccessException: java.lang.Class
null -> java.lang.NullPointerException: Class is null
"#,
        r#"WARNING: A restricted method in java.lang.System has been called
WARNING: java.lang.System::loadLibrary has been called by samples.javacore.loadlibrary.objectops.JniAllocObjectDemo in an unnamed module
WARNING: Use --enable-native-access=ALL-UNNAMED to avoid a warning for callers in this module
WARNING: Restricted methods will be blocked in a future release unless native access is enabled

"#,
        Success,
        0,
        HashMap::default(),
    );
}

#[test]
fn should_resolve_inherited_jni_fields_by_name_and_signature() {
    let lib_dir_path = format!("-Djava.library.path={}", env!("JNI_TEST_LIB_PATH"));
    utils::assert_with_all_args(
        &[&lib_dir_path],
        "samples.javacore.loadlibrary.inheritedfields.JniInheritedFieldsDemo",
        &[],
        r#"inherited=7
hidden int=11
hidden long=22
first field ID is non-null=true
"#,
        r#"WARNING: A restricted method in java.lang.System has been called
WARNING: java.lang.System::loadLibrary has been called by samples.javacore.loadlibrary.inheritedfields.JniInheritedFieldsDemo in an unnamed module
WARNING: Use --enable-native-access=ALL-UNNAMED to avoid a warning for callers in this module
WARNING: Restricted methods will be blocked in a future release unless native access is enabled

"#,
        Success,
        0,
        HashMap::default(),
    );
}

#[test]
fn should_support_jni_is_instance_of() {
    let lib_dir_path = format!("-Djava.library.path={}", env!("JNI_TEST_LIB_PATH"));
    utils::assert_with_all_args(
        &[&lib_dir_path],
        "samples.javacore.loadlibrary.objectops.JniIsInstanceOfDemo",
        &[],
        r#"string/object=true
string/char-sequence=true
string/number=false
int-array/object=true
string-array/object-array=true
string-array/char-sequence-array=true
string-array/integer-array=false
int-array/object-array=false
null/number=true
"#,
        r#"WARNING: A restricted method in java.lang.System has been called
WARNING: java.lang.System::loadLibrary has been called by samples.javacore.loadlibrary.objectops.JniIsInstanceOfDemo in an unnamed module
WARNING: Use --enable-native-access=ALL-UNNAMED to avoid a warning for callers in this module
WARNING: Restricted methods will be blocked in a future release unless native access is enabled

"#,
        Success,
        0,
        HashMap::default(),
    );
}

#[test]
fn should_support_jni_primitive_array_critical() {
    let lib_dir_path = format!("-Djava.library.path={}", env!("JNI_TEST_LIB_PATH"));
    utils::assert_with_all_args(
        &[&lib_dir_path],
        "samples.javacore.loadlibrary.arrayops.JniPrimitiveArrayCriticalDemo",
        &[],
        r#"is copy=true
[40, 20, 60]
[100, 2, 3]
"#,
        r#"WARNING: A restricted method in java.lang.System has been called
WARNING: java.lang.System::loadLibrary has been called by samples.javacore.loadlibrary.arrayops.JniPrimitiveArrayCriticalDemo in an unnamed module
WARNING: Use --enable-native-access=ALL-UNNAMED to avoid a warning for callers in this module
WARNING: Restricted methods will be blocked in a future release unless native access is enabled

"#,
        Success,
        0,
        HashMap::default(),
    );
}

#[test]
fn should_support_jni_is_virtual_thread() {
    let lib_dir_path = format!("-Djava.library.path={}", env!("JNI_TEST_LIB_PATH"));
    utils::assert_with_all_args(
        &[&lib_dir_path],
        "samples.javacore.loadlibrary.threadops.JniIsVirtualThreadDemo",
        &[],
        "platform=false\nvirtual=true\nnon-thread=false\nnull=false\n",
        r#"WARNING: A restricted method in java.lang.System has been called
WARNING: java.lang.System::loadLibrary has been called by samples.javacore.loadlibrary.threadops.JniIsVirtualThreadDemo in an unnamed module
WARNING: Use --enable-native-access=ALL-UNNAMED to avoid a warning for callers in this module
WARNING: Restricted methods will be blocked in a future release unless native access is enabled

"#,
        Success,
        0,
        HashMap::default(),
    );
}

#[test]
fn should_support_jni_direct_byte_buffers() {
    let lib_dir_path = format!("-Djava.library.path={}", env!("JNI_TEST_LIB_PATH"));
    utils::assert_with_all_args(
        &[&lib_dir_path],
        "samples.javacore.loadlibrary.nio.JniDirectBufferDemo",
        &[],
        r#"direct=true
capacity=4
address nonzero=true
values=12,34
filled=7,7
int view capacity=1
heap address=0 capacity=-1
string address=0 capacity=-1
empty capacity=0
negative capacity: JNI NewDirectByteBuffer passed capacity < 0: (-1)
"#,
        r#"WARNING: A restricted method in java.lang.System has been called
WARNING: java.lang.System::loadLibrary has been called by samples.javacore.loadlibrary.nio.JniDirectBufferDemo in an unnamed module
WARNING: Use --enable-native-access=ALL-UNNAMED to avoid a warning for callers in this module
WARNING: Restricted methods will be blocked in a future release unless native access is enabled

"#,
        Success,
        0,
        HashMap::default(),
    );
}

#[test]
fn should_round_trip_reflected_methods_through_jni_ids() {
    let lib_dir_path = format!("-Djava.library.path={}", env!("JNI_TEST_LIB_PATH"));
    utils::assert_with_all_args(
        &[&lib_dir_path],
        "samples.javacore.loadlibrary.reflection.JniReflectedMethodsDemo",
        &[],
        r#"instance=true
static=true
constructor=true
instance id=true
static id=true
constructor id=true
inherited id=true
invoke instance=1
invoke overridden=3
invoke static=2
"#,
        r#"WARNING: A restricted method in java.lang.System has been called
WARNING: java.lang.System::loadLibrary has been called by samples.javacore.loadlibrary.reflection.JniReflectedMethodsDemo in an unnamed module
WARNING: Use --enable-native-access=ALL-UNNAMED to avoid a warning for callers in this module
WARNING: Restricted methods will be blocked in a future release unless native access is enabled

"#,
        Success,
        0,
        HashMap::default(),
    );
}

#[test]
fn should_report_jni_object_reference_types() {
    let lib_dir_path = format!("-Djava.library.path={}", env!("JNI_TEST_LIB_PATH"));
    utils::assert_with_all_args(
        &[&lib_dir_path],
        "samples.javacore.loadlibrary.objectops.JniObjectRefTypeDemo",
        &[],
        "object=1\narray=1\nclass=1\nnull=0\ndangling=0\n",
        r#"WARNING: A restricted method in java.lang.System has been called
WARNING: java.lang.System::loadLibrary has been called by samples.javacore.loadlibrary.objectops.JniObjectRefTypeDemo in an unnamed module
WARNING: Use --enable-native-access=ALL-UNNAMED to avoid a warning for callers in this module
WARNING: Restricted methods will be blocked in a future release unless native access is enabled

"#,
        Success,
        0,
        HashMap::default(),
    );
}

#[test]
fn should_keep_jni_references_as_native_code_makes_and_deletes_them() {
    // A local reference lasts until it is deleted, its frame is popped or its native method
    // returns, and only on its thread; a global or weak global one until it is deleted. Each is a
    // token of its own, and one that is no more is JNIInvalidRefType. A weak global reference does
    // not keep its object from being collected, and refers to null once it is; a global one does.
    // Output matches the reference JVM, the capacities refused without an exception included, but
    // for the deleted local reference in the first and the last line, which HotSpot still takes
    // for a local one.
    let lib_dir_path = format!("-Djava.library.path={}", env!("JNI_TEST_LIB_PATH"));
    utils::assert_with_all_args(
        &[&lib_dir_path],
        "samples.javacore.loadlibrary.references.JniReferencesDemo",
        &[],
        r#"argument, local, global, weak global, and those deleted: [1, 1, 2, 3, 0, 0, 0]
each its own, all to the object, none to another, none to nothing, null is null: [1, 1, 1, 1, 1]
global kept: type=2 same=1 other=0 returned=true
global deleted: type=0
weak global kept: type=3 same=1 other=0 returned=true
weak global deleted: type=0
local kept past its call: type=0
global to null: type=0 returned=null
frames: [1, 1, 0, 1, 0, 1, 1, 1, 0]
capacities: [0, 0, 0, -1, -1, -1, -1, -1, 0, 0]
local references made in one call: 100000
local of a call that came back three times: 1
local on another thread, and on its own: [0, 1]
weak global to garbage, after a collection: type=3 null=1
weak global to an object still held, after a collection: type=3 same=1
global to an object nothing else holds, after a collection: type=2 null=0
after all that: [1, 1, 2, 3, 0, 0, 0]
"#,
        r#"WARNING: A restricted method in java.lang.System has been called
WARNING: java.lang.System::loadLibrary has been called by samples.javacore.loadlibrary.references.JniReferencesDemo in an unnamed module
WARNING: Use --enable-native-access=ALL-UNNAMED to avoid a warning for callers in this module
WARNING: Restricted methods will be blocked in a future release unless native access is enabled

"#,
        Success,
        0,
        HashMap::default(),
    );
}

#[test]
fn should_construct_objects_with_jni_new_object_a() {
    let lib_dir_path = format!("-Djava.library.path={}", env!("JNI_TEST_LIB_PATH"));
    utils::assert_with_all_args(
        &[&lib_dir_path],
        "samples.javacore.loadlibrary.objectops.JniNewObjectADemo",
        &[],
        r#"plain -> ConstructedSample 42:value
super constructor -> DerivedSample 7:base extra=0
throwing constructor -> java.lang.IllegalArgumentException: negative: -1
abstract -> java.lang.InstantiationException: samples.javacore.loadlibrary.objectops.AbstractConstructedSample
null -> java.lang.NullPointerException: Class is null
"#,
        r#"WARNING: A restricted method in java.lang.System has been called
WARNING: java.lang.System::loadLibrary has been called by samples.javacore.loadlibrary.objectops.JniNewObjectADemo in an unnamed module
WARNING: Use --enable-native-access=ALL-UNNAMED to avoid a warning for callers in this module
WARNING: Restricted methods will be blocked in a future release unless native access is enabled

"#,
        Success,
        0,
        HashMap::default(),
    );
}

#[test]
fn should_define_classes_from_jni_byte_buffers() {
    let lib_dir_path = format!("-Djava.library.path={}", env!("JNI_TEST_LIB_PATH"));
    utils::assert_with_all_args(
        &[&lib_dir_path],
        "samples.javacore.loadlibrary.classops.JniDefineClassDemo",
        &[],
        r#"samples.javacore.loadlibrary.classops.DefinedRenamed1 loader=true message=defined through JNI
samples.javacore.loadlibrary.classops.DefinedRenamed2 loader=true message=defined through JNI
wrong name -> java.lang.NoClassDefFoundError
duplicate -> java.lang.LinkageError
malformed -> java.lang.ClassFormatError
"#,
        r#"WARNING: A restricted method in java.lang.System has been called
WARNING: java.lang.System::loadLibrary has been called by samples.javacore.loadlibrary.classops.JniDefineClassDemo in an unnamed module
WARNING: Use --enable-native-access=ALL-UNNAMED to avoid a warning for callers in this module
WARNING: Restricted methods will be blocked in a future release unless native access is enabled

"#,
        Success,
        0,
        HashMap::default(),
    );
}

#[test]
fn should_support_jni_monitor_enter_and_exit() {
    let lib_dir_path = format!("-Djava.library.path={}", env!("JNI_TEST_LIB_PATH"));
    utils::assert_with_all_args(
        &[&lib_dir_path],
        "samples.javacore.loadlibrary.monitor.JniMonitorDemo",
        &[],
        r#"round trip=0
held after return=false
illegal exit caught
enter=0
held after enter=true
other thread BLOCKED, acquired=false
exit=0
other thread acquired after exit=true
null enter caught
held in synchronized native=true
held after synchronized native=false
held in static synchronized native=true
held after static synchronized native=false
released after native threw=true
exit of own monitor inside synchronized method=0
held after exiting own monitor=false
jni exit inside synchronized block=0
block left normally
held after leaving the block=false
"#,
        r#"WARNING: A restricted method in java.lang.System has been called
WARNING: java.lang.System::loadLibrary has been called by samples.javacore.loadlibrary.monitor.JniMonitorDemo in an unnamed module
WARNING: Use --enable-native-access=ALL-UNNAMED to avoid a warning for callers in this module
WARNING: Restricted methods will be blocked in a future release unless native access is enabled

"#,
        Success,
        0,
        HashMap::default(),
    );
}

#[test]
fn should_throw_for_invalid_jni_object_array_access() {
    let lib_dir_path = format!("-Djava.library.path={}", env!("JNI_TEST_LIB_PATH"));
    utils::assert_with_all_args(
        &[&lib_dir_path],
        "samples.javacore.loadlibrary.arrayops.JniObjectArrayBoundsDemo",
        &[],
        r#"set in bounds ok
got value
get in bounds ok
get negative -> java.lang.ArrayIndexOutOfBoundsException: Index -1 out of bounds for length 2
get at length -> java.lang.ArrayIndexOutOfBoundsException: Index 2 out of bounds for length 2
set negative -> java.lang.ArrayIndexOutOfBoundsException: Index -1 out of bounds for length 2
set at length -> java.lang.ArrayIndexOutOfBoundsException: Index 2 out of bounds for length 2
get null -> java.lang.NullPointerException: Array is null
set null -> java.lang.NullPointerException: Array is null
"#,
        r#"WARNING: A restricted method in java.lang.System has been called
WARNING: java.lang.System::loadLibrary has been called by samples.javacore.loadlibrary.arrayops.JniObjectArrayBoundsDemo in an unnamed module
WARNING: Use --enable-native-access=ALL-UNNAMED to avoid a warning for callers in this module
WARNING: Restricted methods will be blocked in a future release unless native access is enabled

"#,
        Success,
        0,
        HashMap::default(),
    );
}

#[test]
fn should_throw_for_invalid_jni_primitive_array_regions() {
    let lib_dir_path = format!("-Djava.library.path={}", env!("JNI_TEST_LIB_PATH"));
    utils::assert_with_all_args(
        &[&lib_dir_path],
        "samples.javacore.loadlibrary.arrayops.JniPrimitiveArrayRegionBoundsDemo",
        &[],
        r#"set in bounds ok
got [1, 2]
get in bounds ok
get empty at length ok
get negative start -> java.lang.ArrayIndexOutOfBoundsException: Array region -1..0 out of bounds for length 2
get past end -> java.lang.ArrayIndexOutOfBoundsException: Array region 1..3 out of bounds for length 2
get overflow -> java.lang.ArrayIndexOutOfBoundsException: Array region 1..2147483648 out of bounds for length 2
set negative length -> java.lang.ArrayIndexOutOfBoundsException: Length -1 is negative
set past end -> java.lang.ArrayIndexOutOfBoundsException: Array region 3..3 out of bounds for length 2
get null -> java.lang.NullPointerException: Array is null
set null -> java.lang.NullPointerException: Array is null
get null buffer -> java.lang.NullPointerException: Buffer is null
set null buffer -> java.lang.NullPointerException: Buffer is null
set null buffer empty ok
"#,
        r#"WARNING: A restricted method in java.lang.System has been called
WARNING: java.lang.System::loadLibrary has been called by samples.javacore.loadlibrary.arrayops.JniPrimitiveArrayRegionBoundsDemo in an unnamed module
WARNING: Use --enable-native-access=ALL-UNNAMED to avoid a warning for callers in this module
WARNING: Restricted methods will be blocked in a future release unless native access is enabled

"#,
        Success,
        0,
        HashMap::default(),
    );
}

#[test]
fn should_convert_modified_utf8_in_jni() {
    let lib_dir_path = format!("-Djava.library.path={}", env!("JNI_TEST_LIB_PATH"));
    utils::assert_with_all_args(
        &[&lib_dir_path],
        "samples.javacore.loadlibrary.stringops.JniModifiedUtf8Demo",
        &[],
        r#"decode empty = ""
decode ascii = "value"
decode two bytes = "\u00e9"
decode three bytes = "\u20ac"
decode surrogate pair = "\ud83d\ude00"
decode lone high surrogate = "a\ud83db"
decode lone low surrogate = "a\ude00b"
decode reversed surrogates = "\ude00\ud83d"
decode modified nul = "a\u0000b"
decode standard four bytes = "\u00f0"
decode truncated three bytes = "\u00e2"
decode lone continuation = "a\u0080"
decode bad continuation = "\u00c3A"
encode empty = [] length=0/0
encode ascii = [76 61 6c 75 65] length=5/5
encode two bytes = [c3 a9] length=2/2
encode three bytes = [e2 82 ac] length=3/3
encode surrogate pair = [ed a0 bd ed b8 80] length=6/6
encode lone high surrogate = [61 ed a0 bd 62] length=5/5
encode lone low surrogate = [61 ed b8 80 62] length=5/5
encode reversed surrogates = [ed b8 80 ed a0 bd] length=6/6
encode modified nul = [61 c0 80 62] length=4/4
"#,
        r#"WARNING: A restricted method in java.lang.System has been called
WARNING: java.lang.System::loadLibrary has been called by samples.javacore.loadlibrary.stringops.JniModifiedUtf8Demo in an unnamed module
WARNING: Use --enable-native-access=ALL-UNNAMED to avoid a warning for callers in this module
WARNING: Restricted methods will be blocked in a future release unless native access is enabled

"#,
        Success,
        0,
        HashMap::default(),
    );
}

#[test]
fn should_throw_for_null_jni_arguments() {
    let lib_dir_path = format!("-Djava.library.path={}", env!("JNI_TEST_LIB_PATH"));
    utils::assert_with_all_args(
        &[&lib_dir_path],
        "samples.javacore.loadlibrary.nullargs.JniNullArgumentsDemo",
        &[],
        r#"GetArrayLength = 3
GetStringLength = 5
GetStringUTFLength = 5
GetStringUTFLengthAsLong = 5
GetStringChars = "value"
GetStringUTFChars = "value"
GetStringCritical = 118
NewString empty = ""
GetObjectClass = class java.lang.String
GetSuperclass = class java.lang.Object
GetSuperclass root = null
IsAssignableFrom = true
NewStringUTF null = null
NewString null -> java.lang.NullPointerException: Buffer is null
GetArrayLength null -> java.lang.NullPointerException: Array is null
GetStringLength null -> java.lang.NullPointerException: String is null
GetStringUTFLength null -> java.lang.NullPointerException: String is null
GetStringUTFLengthAsLong null -> java.lang.NullPointerException: String is null
GetStringChars null -> java.lang.NullPointerException: String is null
GetStringUTFChars null -> java.lang.NullPointerException: String is null
GetStringCritical null -> java.lang.NullPointerException: String is null
GetObjectClass null -> java.lang.NullPointerException: Object is null
GetSuperclass null -> java.lang.NullPointerException: Class is null
IsAssignableFrom null sub -> java.lang.NullPointerException: Class is null
IsAssignableFrom null sup -> java.lang.NullPointerException: Class is null
"#,
        r#"WARNING: A restricted method in java.lang.System has been called
WARNING: java.lang.System::loadLibrary has been called by samples.javacore.loadlibrary.nullargs.JniNullArgumentsDemo in an unnamed module
WARNING: Use --enable-native-access=ALL-UNNAMED to avoid a warning for callers in this module
WARNING: Restricted methods will be blocked in a future release unless native access is enabled

"#,
        Success,
        0,
        HashMap::default(),
    );
}

#[test]
fn should_throw_for_invalid_jni_string_regions() {
    let lib_dir_path = format!("-Djava.library.path={}", env!("JNI_TEST_LIB_PATH"));
    utils::assert_with_all_args(
        &[&lib_dir_path],
        "samples.javacore.loadlibrary.stringops.JniStringRegionBoundsDemo",
        &[],
        r#"get in bounds = "alu"
get empty at length = ""
get negative start -> java.lang.StringIndexOutOfBoundsException
get negative length -> java.lang.StringIndexOutOfBoundsException
get past end -> java.lang.StringIndexOutOfBoundsException
get overflow -> java.lang.StringIndexOutOfBoundsException
utf in bounds = "61 6c 75"
utf non-ascii = "c3 a9 e2 82 ac ed a0 bd ed b8 80"
utf split surrogate = "ed a0 bd"
utf nul char = "61 c0 80 62"
utf empty at length = ""
utf negative start -> java.lang.StringIndexOutOfBoundsException
utf past end -> java.lang.StringIndexOutOfBoundsException
utf overflow -> java.lang.StringIndexOutOfBoundsException
get null buffer empty = "done"
utf null buffer empty = "done"
get null string -> java.lang.NullPointerException: String is null
utf null string -> java.lang.NullPointerException: String is null
get null buffer -> java.lang.NullPointerException: Buffer is null
utf null buffer -> java.lang.NullPointerException: Buffer is null
"#,
        r#"WARNING: A restricted method in java.lang.System has been called
WARNING: java.lang.System::loadLibrary has been called by samples.javacore.loadlibrary.stringops.JniStringRegionBoundsDemo in an unnamed module
WARNING: Use --enable-native-access=ALL-UNNAMED to avoid a warning for callers in this module
WARNING: Restricted methods will be blocked in a future release unless native access is enabled

"#,
        Success,
        0,
        HashMap::default(),
    );
}

#[test]
fn should_check_jni_object_array_store_types() {
    let lib_dir_path = format!("-Djava.library.path={}", env!("JNI_TEST_LIB_PATH"));
    utils::assert_with_all_args(
        &[&lib_dir_path],
        "samples.javacore.loadlibrary.arrayops.JniObjectArrayStoreDemo",
        &[],
        r#"same class ok [value, null]
subclass ok [null, 42]
null ok [null, old]
interface ok [task, null]
primitive array as Object ok [[1], null]
array as Cloneable ok [[1], null]
array as Serializable ok [[a], null]
nested array ok [[a], null]
unrelated class -> java.lang.ArrayStoreException: type mismatch: can not store java.lang.Integer to java.lang.String[1] [old, old]
not an interface implementor -> java.lang.ArrayStoreException: type mismatch: can not store java.lang.String to java.lang.Runnable[0] [null, null]
superclass into subclass array -> java.lang.ArrayStoreException: type mismatch: can not store java.lang.Object to java.lang.Integer[0] [null, null]
primitive array as Object[] -> java.lang.ArrayStoreException: type mismatch: can not store [I to java.lang.Object[1][] [null, null]
object into primitive arrays -> java.lang.ArrayStoreException: type mismatch: can not store java.lang.String to int[0][] [null, null]
object into nested arrays -> java.lang.ArrayStoreException: type mismatch: can not store java.lang.String to java.lang.String[0][][] [null, null]
out of bounds before type check -> java.lang.ArrayIndexOutOfBoundsException: Index 2 out of bounds for length 2 [null, null]
"#,
        r#"WARNING: A restricted method in java.lang.System has been called
WARNING: java.lang.System::loadLibrary has been called by samples.javacore.loadlibrary.arrayops.JniObjectArrayStoreDemo in an unnamed module
WARNING: Use --enable-native-access=ALL-UNNAMED to avoid a warning for callers in this module
WARNING: Restricted methods will be blocked in a future release unless native access is enabled

"#,
        Success,
        0,
        HashMap::default(),
    );
}

#[test]
fn should_call_methods_with_variadic_jni_functions() {
    let lib_dir_path = format!("-Djava.library.path={}", env!("JNI_TEST_LIB_PATH"));
    utils::assert_with_all_args(
        &[&lib_dir_path],
        "samples.jni.variadic.JniVariadicDemo",
        &[],
        // the same as the reference JVM prints
        "variadic calls: passed\n\
        boolean argument 0: false false\n\
        boolean argument 1: true true\n\
        boolean argument 2: true true\n\
        boolean argument 255: true true\n\
        boolean argument 256: false false\n\
        boolean argument 257: true true\n\
        boolean argument -256: false false\n",
        r#"WARNING: A restricted method in java.lang.System has been called
WARNING: java.lang.System::loadLibrary has been called by samples.jni.variadic.JniVariadicDemo in an unnamed module
WARNING: Use --enable-native-access=ALL-UNNAMED to avoid a warning for callers in this module
WARNING: Restricted methods will be blocked in a future release unless native access is enabled

"#,
        Success,
        0,
        HashMap::default(),
    );
}

#[test]
fn should_round_trip_reflected_fields_through_jni_ids() {
    let lib_dir_path = format!("-Djava.library.path={}", env!("JNI_TEST_LIB_PATH"));
    utils::assert_with_all_args(
        &[&lib_dir_path],
        "samples.jni.reflectedfields.JniReflectedFieldsDemo",
        &[],
        // the same as the reference JVM prints
        "Parent.first=true\n\
        Parent.first id=true\n\
        Parent.wide=true\n\
        Parent.wide id=true\n\
        Parent.reference=true\n\
        Parent.reference id=true\n\
        Parent.array=true\n\
        Parent.array id=true\n\
        Parent.shared=true\n\
        Parent.shared id=true\n\
        Child.first=true\n\
        Child.first id=true\n\
        Child.shared=true\n\
        Child.shared id=true\n\
        inherited id=true\n\
        set Parent.first=11\n\
        set Child.first=22\n\
        set Parent.shared=33\n\
        set Child.shared=44\n\
        fields=11 22 33 44\n\
        set Uninitialized.value=7\n\
        Uninitialized.value=7\n\
        Throwing.value 1: java.lang.ExceptionInInitializerError: null, caused by java.lang.IllegalStateException: boom\n\
        Throwing.value 2: java.lang.NoClassDefFoundError: Could not initialize class samples.jni.reflectedfields.Throwing\n\
        new Field=true, accessible=false\n\
        isStatic of the modifiers=true\n",
        r#"WARNING: A restricted method in java.lang.System has been called
WARNING: java.lang.System::loadLibrary has been called by samples.jni.reflectedfields.JniReflectedFieldsDemo in an unnamed module
WARNING: Use --enable-native-access=ALL-UNNAMED to avoid a warning for callers in this module
WARNING: Restricted methods will be blocked in a future release unless native access is enabled

"#,
        Success,
        0,
        HashMap::default(),
    );
}

#[test]
fn should_support_thread_pool_executor() {
    assert_success(
        "samples.concurrency.advancedpooldemo.AdvancedPoolDemo",
        r#"=== Submission trace (deterministic: nothing completes yet) ===
core=2  max=4  queueCapacity=5  -> capacity before reject = 9

Task  1  ->  SPAWN THREAD   (poolSize 0 -> 1, queued=0)
Task  2  ->  SPAWN THREAD   (poolSize 1 -> 2, queued=0)
Task  3  ->  ENQUEUE        (poolSize=2, queued 0 -> 1)
Task  4  ->  ENQUEUE        (poolSize=2, queued 1 -> 2)
Task  5  ->  ENQUEUE        (poolSize=2, queued 2 -> 3)
Task  6  ->  ENQUEUE        (poolSize=2, queued 3 -> 4)
Task  7  ->  ENQUEUE        (poolSize=2, queued 4 -> 5)
Task  8  ->  SPAWN THREAD   (poolSize 2 -> 3, queued=5)
Task  9  ->  SPAWN THREAD   (poolSize 3 -> 4, queued=5)
Task 10  ->  REJECTED       (poolSize=4 at max, queue full)
Task 11  ->  REJECTED       (poolSize=4 at max, queue full)
Task 12  ->  REJECTED       (poolSize=4 at max, queue full)

=== Final summary (stable) ===
Executed tasks : [1, 2, 3, 4, 5, 6, 7, 8, 9]
Rejected tasks : [10, 11, 12]
Completed count: 9
Largest pool   : 4
"#,
    );
}

#[test]
fn should_compute_dynamic_constants() {
    // Constants that a bootstrap method computes (JVMS §5.4.3.6), of each primitive type and of
    // objects: the method runs once for a constant, takes static arguments of every kind, and
    // its error is thrown again at each later load
    utils::assert_same_as_reference_jvm(
        &[],
        "samples.javacore.invoke.dynamicconstants.DynamicConstantsExample",
        ExecutionResult::Success,
    );
}

#[test]
fn should_tell_a_program_of_the_vm_and_of_the_machine() {
    // `java.lang.management`: the beans of the runtime, the classes, the heap, its collector and
    // the operating system, and the server that has them. The fixture prints what is true of
    // every VM, not the numbers of this one.
    utils::assert_same_as_reference_jvm(
        &[],
        "samples.javacore.management.ManagementExample",
        ExecutionResult::Success,
    );
}

#[test]
fn should_give_the_stack_of_every_thread() {
    // `Thread.getAllStackTraces`: the calling thread, one that is parked, and none that has ended.
    // Output matches the reference JVM.
    utils::assert_same_as_reference_jvm(
        &[],
        "samples.concurrency.threads.AllStackTracesExample",
        ExecutionResult::Success,
    );
}

#[test]
fn should_dump_the_heap_to_a_file_that_tools_read() {
    // `HotSpotDiagnosticMXBean.dumpHeap`: the fixture reads the file, looks whether all that it
    // refers to is there, and prints the objects of its own classes with their fields. Output
    // matches the reference JVM.
    utils::assert_same_as_reference_jvm(
        &[],
        "samples.javacore.management.HeapDumpExample",
        ExecutionResult::Success,
    );
}

#[test]
fn should_do_the_commands_of_jcmd_for_a_bean() {
    // `DiagnosticCommandMBean`, as JConsole shows it: what the commands tell of themselves, what
    // some of them give, and the ones that are refused. Output matches the reference JVM.
    utils::assert_same_as_reference_jvm(
        &[],
        "samples.javacore.management.DiagnosticCommandsExample",
        ExecutionResult::Success,
    );
}

#[test]
fn should_tell_of_a_thread_that_was_joined_as_of_one_that_ended() {
    // Two thousand threads, each started and joined: from then on it has no processor time and
    // no information, is not among the live threads and is not counted with them. A thread that
    // ends is taken off the list of the live ones before anyone can see that it is not alive.
    // Output matches the reference JVM.
    utils::assert_same_as_reference_jvm(
        &[],
        "samples.javacore.management.EndedThreadsExample",
        ExecutionResult::Success,
    );
}

#[test]
fn should_tell_a_program_of_its_threads() {
    // `ThreadMXBean`: the counts, the state, the stack and the locks of threads that are blocked,
    // wait, are parked and sleep, how long each stood still and had a processor, and the
    // threads of a deadlock of monitors and of locks. And the options of the VM
    utils::assert_same_as_reference_jvm(
        &[],
        "samples.javacore.management.ThreadManagementExample",
        ExecutionResult::Success,
    );
}

#[cfg(unix)]
#[test]
fn should_start_other_programs() {
    // `ProcessBuilder` and `ProcessHandle`: the input, the output and the exit codes of other
    // programs, their environment, directory and files, why one does not start, how one is
    // ended, and what the system tells of the processes
    utils::assert_same_as_reference_jvm(
        &[],
        "samples.javacore.process.ProcessExample",
        ExecutionResult::Success,
    );
}

#[test]
fn should_load_a_program_with_a_class_loader_of_its_own() {
    // A `URLClassLoader` loads a program that the class path does not have, as the launcher in a
    // JAR does: the classes that its code, its superclasses and its signatures name come from
    // that loader, and so do those of its lambdas, patterns and method handles
    utils::assert_same_as_reference_jvm(
        &[],
        "samples.loader.ownclassloader.OwnClassLoaderExample",
        ExecutionResult::Success,
    );
}

#[test]
fn should_write_objects_to_bytes_and_read_them_again() {
    // Java serialization: classes with a constructor of a superclass that is not serializable,
    // with methods of their own for it, records, enums, arrays, collections and classes
    utils::assert_same_as_reference_jvm(
        &[],
        "samples.io.serialization.SerializationExample",
        ExecutionResult::Success,
    );
}

#[test]
fn should_answer_a_tool_that_asks_the_beans_by_remote_calls() {
    // JMX over RMI, as JConsole asks a VM: the server and the client are in the one program
    utils::assert_same_as_reference_jvm(
        &[],
        "samples.javacore.management.RemoteManagementExample",
        ExecutionResult::Success,
    );
}

#[test]
fn should_give_an_object_an_identity_hash_code_above_zero() {
    // The hash code of `Object.hashCode` and `System.identityHashCode`: zero for null, above zero
    // for every object, and spread over a table that takes its remainder
    utils::assert_same_as_reference_jvm(
        &[],
        "samples.javacore.lang.identityhashcode.IdentityHashCodeExample",
        ExecutionResult::Success,
    );
}
