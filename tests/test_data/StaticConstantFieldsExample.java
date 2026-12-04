package samples.fields.staticinitialization.constants;

import java.lang.invoke.MethodHandle;
import java.lang.invoke.MethodHandles;

public class StaticConstantFieldsExample {
    public static void main(String[] args) throws Throwable {
        // javac inlines a compile-time constant wherever it is used and compiles no store for it into <clinit>,
        // so the field itself holds the value only if the JVM takes it from the ConstantValue attribute.
        // A method handle reads the field itself.
        Class<?> constants = Constants.class;
        print("BOOLEAN", String.valueOf((boolean) getter(constants, "BOOLEAN", boolean.class).invokeExact()));
        print("BYTE", String.valueOf((byte) getter(constants, "BYTE", byte.class).invokeExact()));
        // a char is shown as its code to keep the output printable
        print("CHAR", String.valueOf((int) (char) getter(constants, "CHAR", char.class).invokeExact()));
        print("SHORT", String.valueOf((short) getter(constants, "SHORT", short.class).invokeExact()));
        print("INT", String.valueOf((int) getter(constants, "INT", int.class).invokeExact()));
        print("LONG", String.valueOf((long) getter(constants, "LONG", long.class).invokeExact()));
        print("FLOAT", String.valueOf((float) getter(constants, "FLOAT", float.class).invokeExact()));
        print("DOUBLE", String.valueOf((double) getter(constants, "DOUBLE", double.class).invokeExact()));
        String string = (String) getter(constants, "STRING", String.class).invokeExact();
        print("STRING", quoted(string));
        print("EMPTY_STRING", quoted((String) getter(constants, "EMPTY_STRING", String.class).invokeExact()));
        Integer notAConstant = (Integer) getter(constants, "NOT_A_CONSTANT", Integer.class).invokeExact();
        print("NOT_A_CONSTANT", String.valueOf(notAConstant));
        System.out.println("Same instance as the literal: " + (string == "constant"));

        Class<?> interfaceConstants = InterfaceConstants.class;
        print("InterfaceConstants.LIMIT",
                String.valueOf((int) getter(interfaceConstants, "LIMIT", int.class).invokeExact()));
        print("InterfaceConstants.NAME",
                quoted((String) getter(interfaceConstants, "NAME", String.class).invokeExact()));

        print("Seen by its own initializer", String.valueOf(SelfInspecting.SEEN_BY_INITIALIZER));
        new Derived();
        print("Seen by the superclass initializer", String.valueOf(Base.seenBySuperclassInitializer));
    }

    private static MethodHandle getter(Class<?> clazz, String name, Class<?> type)
            throws ReflectiveOperationException {
        return MethodHandles.lookup().findStaticGetter(clazz, name, type);
    }

    private static String quoted(String value) {
        return '"' + value + '"';
    }

    private static void print(String name, String value) {
        System.out.println(name + " = " + value);
    }
}

class Constants {
    static final boolean BOOLEAN = true;
    static final byte BYTE = Byte.MIN_VALUE;
    static final char CHAR = Character.MAX_VALUE;
    static final short SHORT = Short.MIN_VALUE;
    static final int INT = Integer.MIN_VALUE;
    static final long LONG = Long.MIN_VALUE;
    static final float FLOAT = Float.MAX_VALUE;
    static final double DOUBLE = Double.MIN_VALUE;
    static final String STRING = "constant";
    static final String EMPTY_STRING = "";
    // not a compile-time constant: it has no ConstantValue attribute and <clinit> assigns it
    static final Integer NOT_A_CONSTANT = 42;
}

interface InterfaceConstants {
    int LIMIT = 100;
    String NAME = "interface constant";
}

class SelfInspecting {
    static final int ANSWER = 42;
    static final int SEEN_BY_INITIALIZER;

    static {
        try {
            // the constant is in place before <clinit> starts
            SEEN_BY_INITIALIZER =
                    (int) MethodHandles.lookup().findStaticGetter(SelfInspecting.class, "ANSWER", int.class).invokeExact();
        } catch (Throwable e) {
            throw new ExceptionInInitializerError(e);
        }
    }
}

class Base {
    static int seenBySuperclassInitializer;

    static {
        try {
            // Derived is being initialized and waits for this class: its constants were set first
            seenBySuperclassInitializer =
                    (int) MethodHandles.lookup().findStaticGetter(Derived.class, "VALUE", int.class).invokeExact();
        } catch (Throwable e) {
            throw new ExceptionInInitializerError(e);
        }
    }
}

class Derived extends Base {
    static final int VALUE = 7;
}
