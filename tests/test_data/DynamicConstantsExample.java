package samples.javacore.invoke.dynamicconstants;

import java.io.IOException;
import java.lang.classfile.ClassFile;
import java.lang.classfile.CodeBuilder;
import java.lang.classfile.TypeKind;
import java.lang.constant.ClassDesc;
import java.lang.constant.ConstantDesc;
import java.lang.constant.ConstantDescs;
import java.lang.constant.DirectMethodHandleDesc;
import java.lang.constant.DynamicCallSiteDesc;
import java.lang.constant.DynamicConstantDesc;
import java.lang.constant.MethodHandleDesc;
import java.lang.constant.MethodTypeDesc;
import java.lang.invoke.CallSite;
import java.lang.invoke.ConstantCallSite;
import java.lang.invoke.MethodHandle;
import java.lang.invoke.MethodHandles;
import java.lang.invoke.MethodType;
import java.lang.invoke.VarHandle;
import java.lang.reflect.InvocationTargetException;
import java.util.Arrays;
import java.util.LinkedHashMap;
import java.util.Map;
import java.util.function.Consumer;

/**
 * Constants that a bootstrap method computes when an instruction loads them for the first time
 * (JVMS 5.4.3.6). {@code javac} writes them for a {@code switch} over constants of an enum and
 * patterns. The class that loads all the others is made here.
 */
public class DynamicConstantsExample {
    private static final ClassDesc HERE = DynamicConstantsExample.class.describeConstable().orElseThrow();
    private static final ClassDesc GENERATED =
            ClassDesc.of("samples.javacore.invoke.dynamicconstants.GeneratedConstants");

    static final String SHARED = new String("shared");
    static int calls;

    public static void main(String[] args) throws Throwable {
        Map<String, Object> results = new LinkedHashMap<>();
        Class<?> generated = MethodHandles.lookup().defineClass(generate());

        System.out.println("== primitive types");
        for (String name : new String[] {"aBoolean", "aByte", "aChar", "aShort", "anInt", "aFloat", "aLong", "aDouble"}) {
            Object value = call(generated, name);
            System.out.println(name + ": " + value + " " + value.getClass().getSimpleName());
        }

        System.out.println("== objects");
        for (String name : new String[] {"aNull", "aClass", "anEnum", "aHandleResult"}) {
            System.out.println(name + ": " + call(generated, name));
        }
        System.out.println("aStatic is the field: " + (call(generated, "aStatic") == SHARED));
        VarHandle elements = (VarHandle) call(generated, "aVarHandle");
        int[] array = {1, 2, 3};
        System.out.println("aVarHandle: " + (int) elements.getAndAdd(array, 1, 40) + " " + Arrays.toString(array));

        System.out.println("== one result for a constant");
        calls = 0;
        Object first = call(generated, "anObject");
        for (int i = 0; i < 1000; i++) {
            if (call(generated, "anObject") != first) {
                System.out.println("another object at " + i);
            }
        }
        System.out.println("the other instruction: " + (call(generated, "theSameObject") == first));
        System.out.println("calls: " + calls);
        for (int i = 0; i < 3; i++) {
            call(generated, "aCountedNull");
        }
        System.out.println("calls with null: " + calls);
        System.out.println("sum: " + call(generated, "sumInALoop"));

        System.out.println("== arguments");
        System.out.println(call(generated, "arguments"));
        System.out.println(call(generated, "manyArguments"));
        System.out.println(call(generated, "ofACall"));

        System.out.println("== a switch");
        for (Card card : new Card[] {Suit.CLUBS, Suit.HEARTS, new Joker(1), new Joker(2)}) {
            System.out.println(name(card));
        }

        System.out.println("== errors");
        for (String name : new String[] {"throwsException", "throwsError", "wrongClass", "argumentThrows"}) {
            for (int time = 0; time < 2; time++) {
                fail(generated, name);
            }
        }
        try {
            call(generated, "nullForAnInt");
        } catch (BootstrapMethodError e) {
            System.out.println("nullForAnInt: by " + e.getCause().getClass());
        }
        System.out.println("calls: " + calls);
    }

    sealed interface Card permits Suit, Joker { }

    enum Suit implements Card { CLUBS, HEARTS }

    record Joker(int number) implements Card { }

    private static String name(Card card) {
        return switch (card) {
            case Suit.CLUBS -> "clubs";
            case Suit.HEARTS -> "hearts";
            case Joker(int number) when number > 1 -> "a joker more";
            case Joker joker -> joker.toString();
        };
    }

    private static Object call(Class<?> generated, String name) throws Throwable {
        try {
            return generated.getMethod(name).invoke(null);
        } catch (InvocationTargetException e) {
            throw e.getCause();
        }
    }

    private static void fail(Class<?> generated, String name) {
        try {
            System.out.println(name + ": " + call(generated, name));
        } catch (Throwable e) {
            System.out.println(name + ": " + e);
            for (Throwable cause = e.getCause(); cause != null; cause = cause.getCause()) {
                System.out.println("  by " + cause);
            }
        }
    }

    // The bootstrap methods.

    public static Object describe(MethodHandles.Lookup lookup, String name, Class<?> type, Object... arguments) {
        StringBuilder text = new StringBuilder(lookup.lookupClass().getPackageName());
        text.append(' ').append(name).append(' ').append(type.getSimpleName());
        for (Object argument : arguments) {
            text.append(' ').append(argument);
            if (argument != null && !(argument instanceof MethodHandle)) {
                text.append(':').append(argument.getClass().getSimpleName());
            }
        }
        return text.toString();
    }

    public static CallSite callSite(
            MethodHandles.Lookup lookup, String name, MethodType type, Object... arguments) {
        Object text = describe(lookup, name, type.returnType(), arguments);
        return new ConstantCallSite(MethodHandles.constant(Object.class, text));
    }

    public static Object counted(MethodHandles.Lookup lookup, String name, Class<?> type) {
        calls++;
        return name.equals("null") ? null : new Object();
    }

    public static Object failing(MethodHandles.Lookup lookup, String name, Class<?> type) throws Exception {
        calls++;
        if (name.equals("error")) {
            throw new IllegalAccessError("an error, call " + calls);
        }
        throw new IOException("an exception, call " + calls);
    }

    public static boolean number(MethodHandles.Lookup lookup, String name, Class<?> type) {
        return name.equals("true");
    }

    public static String join(String left, int number, long wide) {
        return left + number + wide;
    }

    // The class that loads the constants.

    private static DirectMethodHandleDesc bootstrap(String name, Class<?>... arguments) {
        ClassDesc result = name.equals("number") ? ConstantDescs.CD_boolean : ConstantDescs.CD_Object;
        ClassDesc[] types = Arrays.stream(arguments).map(c -> c.describeConstable().orElseThrow()).toArray(ClassDesc[]::new);
        return ConstantDescs.ofConstantBootstrap(HERE, name, result, types);
    }

    private static DynamicConstantDesc<?> constant(
            DirectMethodHandleDesc bootstrap, String name, ClassDesc type, ConstantDesc... arguments) {
        return DynamicConstantDesc.ofNamed(bootstrap, name, type, arguments);
    }

    /** A constant with the value of {@code valueOf}, or of another static method, of {@code text}. */
    private static DynamicConstantDesc<?> parsed(ClassDesc owner, String method, ClassDesc type, String text) {
        return constant(ConstantDescs.BSM_INVOKE, "_", type,
                MethodHandleDesc.ofMethod(DirectMethodHandleDesc.Kind.STATIC, owner, method,
                        MethodTypeDesc.of(type, ConstantDescs.CD_String)), text);
    }

    private static byte[] generate() {
        DirectMethodHandleDesc describe = bootstrap("describe", Object[].class);
        DirectMethodHandleDesc counted = bootstrap("counted");
        DirectMethodHandleDesc failing = bootstrap("failing");
        DirectMethodHandleDesc number = bootstrap("number");
        DynamicConstantDesc<?> yes = constant(number, "true", ConstantDescs.CD_boolean);
        DynamicConstantDesc<?> aByte = parsed(ConstantDescs.CD_Byte, "parseByte", ConstantDescs.CD_byte, "-8");
        DynamicConstantDesc<?> aShort = parsed(ConstantDescs.CD_Short, "parseShort", ConstantDescs.CD_short, "-1600");
        DynamicConstantDesc<?> anInt = parsed(ConstantDescs.CD_Integer, "parseInt", ConstantDescs.CD_int, "-320000");
        DynamicConstantDesc<?> aFloat = parsed(ConstantDescs.CD_Float, "parseFloat", ConstantDescs.CD_float, "1.5");
        DynamicConstantDesc<?> aLong =
                parsed(ConstantDescs.CD_Long, "parseLong", ConstantDescs.CD_long, "-6400000000000");
        DynamicConstantDesc<?> aDouble =
                parsed(ConstantDescs.CD_Double, "parseDouble", ConstantDescs.CD_double, "-2.25");
        DynamicConstantDesc<?> aChar = constant(ConstantDescs.BSM_EXPLICIT_CAST, "_", ConstantDescs.CD_char, 0xFFE9);
        DynamicConstantDesc<?> anObject = constant(counted, "object", ConstantDescs.CD_Object);
        DynamicConstantDesc<?> inner = constant(describe, "inner", ConstantDescs.CD_Object, aLong, yes);
        ConstantDesc[] many = new ConstantDesc[240];
        Arrays.setAll(many, i -> i % 2 == 0 ? (ConstantDesc) (i % 7) : (ConstantDesc) (double) (i % 5));

        return ClassFile.of().build(GENERATED, builder -> {
            Consumer<Map.Entry<String, ConstantDesc>> load = entry -> {
                ClassDesc type = ((DynamicConstantDesc<?>) entry.getValue()).constantType();
                builder.withMethodBody(entry.getKey(), MethodTypeDesc.of(type),
                        ClassFile.ACC_PUBLIC | ClassFile.ACC_STATIC,
                        code -> code.loadConstant(entry.getValue())
                                .return_(TypeKind.from(type)));
            };
            Map<String, ConstantDesc> constants = new LinkedHashMap<>();
            constants.put("aBoolean", yes);
            constants.put("aByte", aByte);
            constants.put("aChar", aChar);
            constants.put("aShort", aShort);
            constants.put("anInt", anInt);
            constants.put("aFloat", aFloat);
            constants.put("aLong", aLong);
            constants.put("aDouble", aDouble);
            constants.put("aNull", constant(ConstantDescs.BSM_NULL_CONSTANT, "_", ConstantDescs.CD_String));
            constants.put("aClass", constant(ConstantDescs.BSM_PRIMITIVE_CLASS, "J", ConstantDescs.CD_Class));
            constants.put("anEnum", constant(ConstantDescs.BSM_ENUM_CONSTANT, "SECONDS",
                    ClassDesc.of("java.util.concurrent.TimeUnit")));
            constants.put("aStatic", constant(ConstantDescs.BSM_GET_STATIC_FINAL, "SHARED",
                    ConstantDescs.CD_String, HERE));
            constants.put("aVarHandle", constant(ConstantDescs.BSM_VARHANDLE_ARRAY, "_",
                    ConstantDescs.CD_VarHandle, ConstantDescs.CD_int.arrayType()));
            constants.put("aHandleResult", constant(ConstantDescs.BSM_INVOKE, "_", ConstantDescs.CD_String,
                    MethodHandleDesc.ofMethod(DirectMethodHandleDesc.Kind.STATIC, HERE, "join",
                            MethodTypeDesc.of(ConstantDescs.CD_String, ConstantDescs.CD_String,
                                    ConstantDescs.CD_int, ConstantDescs.CD_long)),
                    "joined ", 7, 1L << 40));
            constants.put("anObject", anObject);
            constants.put("theSameObject", anObject);
            constants.put("aCountedNull", constant(counted, "null", ConstantDescs.CD_Object));
            constants.put("arguments", constant(describe, "outer", ConstantDescs.CD_Object,
                    1, 2.5f, 1L << 33, 4.75, "text", ConstantDescs.CD_List,
                    MethodTypeDesc.of(ConstantDescs.CD_void, ConstantDescs.CD_int),
                    yes, aByte, aChar, aShort, aFloat, aDouble, inner, ConstantDescs.NULL));
            constants.put("manyArguments", constant(describe, "many", ConstantDescs.CD_Object, many));
            constants.put("throwsException", constant(failing, "exception", ConstantDescs.CD_Object));
            constants.put("throwsError", constant(failing, "error", ConstantDescs.CD_Object));
            constants.put("wrongClass", constant(describe, "wrong", ConstantDescs.CD_Integer));
            constants.put("nullForAnInt", constant(counted, "null", ConstantDescs.CD_int));
            constants.put("argumentThrows", constant(describe, "outer", ConstantDescs.CD_Object,
                    constant(failing, "exception", ConstantDescs.CD_Object)));
            constants.entrySet().forEach(load);

            builder.withMethodBody("ofACall", MethodTypeDesc.of(ConstantDescs.CD_Object),
                    ClassFile.ACC_PUBLIC | ClassFile.ACC_STATIC,
                    code -> code.invokedynamic(DynamicCallSiteDesc.of(
                                    ConstantDescs.ofCallsiteBootstrap(HERE, "callSite", ConstantDescs.CD_CallSite,
                                            ConstantDescs.CD_Object.arrayType()),
                                    "call", MethodTypeDesc.of(ConstantDescs.CD_Object),
                                    1L << 33, 4.75, 3, yes, aLong, inner))
                            .areturn());
            builder.withMethodBody("sumInALoop", MethodTypeDesc.of(ConstantDescs.CD_double),
                    ClassFile.ACC_PUBLIC | ClassFile.ACC_STATIC,
                    code -> sumInALoop(code, anInt, aLong, aDouble));
        });
    }

    /** Adds an {@code int}, a {@code long} and a {@code double} of a constant, 20000 times. */
    private static void sumInALoop(CodeBuilder code, ConstantDesc anInt, ConstantDesc aLong, ConstantDesc aDouble) {
        code.dconst_0().dstore(0).ldc(20000).istore(2);
        code.block(loop -> loop
                .dload(0)
                .loadConstant(anInt).i2d().dadd()
                .loadConstant(aLong).l2d().dadd()
                .loadConstant(aDouble).dadd()
                .dstore(0)
                .iinc(2, -1)
                .iload(2)
                .ifne(loop.startLabel()));
        code.dload(0).dreturn();
    }
}
