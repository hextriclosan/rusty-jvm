package samples.jni.reflectedfields;

import java.lang.reflect.Field;
import java.lang.reflect.Modifier;

class Parent {
    public int first;
    public long wide;
    private Object reference;
    public int[] array;
    public static int shared;
}

class Child extends Parent {
    // these hide the fields of Parent
    public int first;
    public static int shared;
}

class Uninitialized {
    // not a constant variable, so it is set when the class is initialized
    static int value = Integer.parseInt("5");
}

class Throwing {
    static int value = fail();

    static int fail() {
        throw new IllegalStateException("boom");
    }
}

public class JniReflectedFieldsDemo {
    static {
        System.loadLibrary("jni_test_lib");
    }

    private static native Field roundTrip(Field reflected, Class<?> target, boolean isStatic);

    private static native boolean sameIdAsLookup(Field reflected, Class<?> lookupClass, String name, String signature, boolean isStatic);

    private static native int setInt(Field reflected, Object receiver, Class<?> target, int value, boolean isStatic);

    // passes isStatic to ToReflectedField as C may: any nonzero byte for true
    private static native Field roundTripWithFlag(Field reflected, Class<?> target, int isStatic);

    private static native boolean hasId(Field reflected);

    public static void main(String[] args) throws Exception {
        for (Class<?> declaring : new Class<?>[] {Parent.class, Child.class}) {
            for (Field field : declaring.getDeclaredFields()) {
                boolean isStatic = Modifier.isStatic(field.getModifiers());
                String name = declaring.getSimpleName() + "." + field.getName();
                // a field of Parent comes back as declared there when it is asked of Child
                System.out.println(name + "=" + field.equals(roundTrip(field, Child.class, isStatic)));
                System.out.println(name + " id=" + sameIdAsLookup(field, declaring, field.getName(), field.getType().descriptorString(), isStatic));
            }
        }
        Field inherited = Parent.class.getDeclaredField("wide");
        System.out.println("inherited id=" + sameIdAsLookup(inherited, Child.class, "wide", "J", false));

        Child receiver = new Child();
        System.out.println("set Parent.first=" + setInt(Parent.class.getDeclaredField("first"), receiver, Parent.class, 11, false));
        System.out.println("set Child.first=" + setInt(Child.class.getDeclaredField("first"), receiver, Child.class, 22, false));
        System.out.println("set Parent.shared=" + setInt(Parent.class.getDeclaredField("shared"), null, Parent.class, 33, true));
        System.out.println("set Child.shared=" + setInt(Child.class.getDeclaredField("shared"), null, Child.class, 44, true));
        System.out.println("fields=" + ((Parent) receiver).first + " " + receiver.first + " " + Parent.shared + " " + Child.shared);

        // asking for the ID initializes the class, so its initializer doesn't undo the store
        Field uninitialized = Uninitialized.class.getDeclaredField("value");
        System.out.println("set Uninitialized.value=" + setInt(uninitialized, null, Uninitialized.class, 7, true));
        System.out.println("Uninitialized.value=" + Uninitialized.value);

        // the exceptions of a class that fails to initialize
        Field throwing = Throwing.class.getDeclaredField("value");
        for (int attempt = 1; attempt <= 2; attempt++) {
            try {
                System.out.println("Throwing.value id=" + hasId(throwing));
            } catch (Throwable thrown) {
                System.out.println("Throwing.value " + attempt + ": " + thrown.getClass().getName() + ": " + thrown.getMessage()
                        + (attempt == 1 ? ", caused by " + thrown.getCause() : ""));
            }
        }

        // every Field is a new one, which its caller may change
        Field reference = Parent.class.getDeclaredField("reference");
        Field first = roundTrip(reference, Parent.class, false);
        first.setAccessible(true);
        Field second = roundTrip(reference, Parent.class, false);
        System.out.println("new Field=" + (first != second && second != reference) + ", accessible=" + second.isAccessible());

        Field shared = Parent.class.getDeclaredField("shared");
        System.out.println("isStatic of the modifiers=" + shared.equals(roundTripWithFlag(shared, Parent.class, Modifier.STATIC)));
    }
}
