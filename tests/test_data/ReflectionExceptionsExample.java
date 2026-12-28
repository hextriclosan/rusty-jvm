package samples.reflection.exceptions;

import java.lang.reflect.Constructor;
import java.lang.reflect.InvocationTargetException;
import java.lang.reflect.Method;

/**
 * What a call by reflection does before the method runs and when the method throws: it
 * initializes the class that declares the method, and it wraps the exception of the method in
 * an InvocationTargetException.
 *
 * <p>The first part joins no strings with {@code +} and makes no lambda. So nothing of
 * java.lang.invoke is in use there, and the JDK calls a method by a native of the VM. The
 * second part runs after a lambda, when the JDK calls by method handles.
 */
public class ReflectionExceptionsExample {

    static class Late {
        static { System.out.println("  Late is initialized"); }
        public Late() { System.out.println("  Late is made"); }
        public Late(int size) { System.out.println("  Late is made of an int"); }
    }

    static class Other {
        static { System.out.println("  Other is initialized"); }
        static int twice(int value) { return 2 * value; }
    }

    static class Refused {
        static { System.out.println("  Refused is initialized"); }
        static int twice(int value) { return 2 * value; }
        public Refused(int size) { }
    }

    static class Broken {
        static int uses;
        static {
            uses = 1;
            if (uses == 1) {
                throw new IllegalStateException("broken");
            }
        }
        static int twice(int value) { return 2 * value; }
        public Broken() { }
    }

    static class Base {
        static { System.out.println("  Base is initialized"); }
        public static String name() { return "base"; }
    }

    static class Derived extends Base {
        static { System.out.println("  Derived is initialized"); }
    }

    interface Greeter {
        String WORD = word();
        static String word() {
            System.out.println("  Greeter is initialized");
            return "hello";
        }
        static String greet() { return "greeting"; }
    }

    static class Thrower {
        int made;
        public Thrower() { made = 1; }
        public Thrower(String why) { throw new IllegalArgumentException(why); }
        static void checked() throws Exception { throw new Exception("checked"); }
        static void unchecked() { throw new IllegalStateException("unchecked"); }
        static void error() { throw new AssertionError("error"); }
        static Object deep(int levels) { return levels == 0 ? new int[1][-1] : deep(levels - 1); }
        void onObject() { throw new UnsupportedOperationException("on an object"); }
        static void illegalArgument() { throw new IllegalArgumentException("of the method"); }
        static void nullPointer() { Object none = null; none.hashCode(); }
        static void classCast() { Object text = "text"; Integer number = (Integer) text; }
        static int third(int round) {
            if (round % 3 == 0) {
                throw new ArithmeticException("a third");
            }
            return round;
        }
        static Object again() throws Exception {
            return Thrower.class.getDeclaredMethod("unchecked").invoke(null);
        }
        static int cleaned;
        static void cleans() {
            try {
                throw new IllegalStateException("cleaned");
            } finally {
                cleaned++;
            }
        }
    }

    // the classes of the second part: nothing uses them before
    static class LateAgain {
        static { System.out.println("  LateAgain is initialized"); }
        public LateAgain() { System.out.println("  LateAgain is made"); }
    }

    static class OtherAgain {
        static { System.out.println("  OtherAgain is initialized"); }
        static int twice(int value) { return 2 * value; }
    }

    static class BrokenAgain {
        static int uses;
        static {
            uses = 1;
            if (uses == 1) {
                throw new IllegalStateException("broken again");
            }
        }
        static int twice(int value) { return 2 * value; }
    }

    /** The class of an exception, its words if this program wrote them, and its causes. */
    static void tell(Throwable thrown, boolean words) {
        System.out.print(thrown.getClass().getName());
        if (words && thrown.getMessage() != null) {
            System.out.print(" (");
            System.out.print(thrown.getMessage());
            System.out.print(")");
        }
        if (thrown.getCause() != null) {
            System.out.print(" of ");
            tell(thrown.getCause(), words);
        }
    }

    static void call(String what, boolean words, Method method, Object on, Object... arguments) {
        System.out.print(what);
        System.out.print(": ");
        try {
            System.out.println(method.invoke(on, arguments));
        } catch (Throwable thrown) {
            tell(thrown, words);
            System.out.println();
        }
    }

    static void make(String what, Constructor<?> constructor, Object... arguments) {
        System.out.print(what);
        System.out.print(": ");
        try {
            String name = constructor.newInstance(arguments).getClass().getName();
            System.out.println(name.substring(name.lastIndexOf('$') + 1));
        } catch (Throwable thrown) {
            tell(thrown, true);
            System.out.println();
        }
    }

    public static void main(String[] args) throws Exception {
        System.out.println("before java.lang.invoke is in use");

        // 1. the class that declares the method is initialized, once, before the call
        make("a constructor", Late.class.getConstructor());
        make("another of the class", Late.class.getConstructor(int.class), 1);
        Method twice = Other.class.getDeclaredMethod("twice", int.class);
        call("a static method", true, twice, null, 4);
        call("the method again", true, twice, null, 5);
        call("a static method of a superclass, asked of the subclass", true, Derived.class.getMethod("name"), null);
        call("a static method of an interface", true, Greeter.class.getDeclaredMethod("greet"), null);
        call("a call that is refused", false, Refused.class.getDeclaredMethod("twice", int.class), null);
        make("a constructor that is refused", Refused.class.getConstructor(int.class));
        call("the method of that class", true, Refused.class.getDeclaredMethod("twice", int.class), null, 1);

        // 2. what the initializer throws is thrown as it is, and the class stays out of use
        Method broken = Broken.class.getDeclaredMethod("twice", int.class);
        call("an initializer that throws", true, broken, null, 1);
        call("its class after that", false, broken, null, 1);
        System.out.print("a constructor of it: ");
        try {
            Broken.class.getConstructor().newInstance();
            System.out.println("made");
        } catch (Throwable thrown) {
            tell(thrown, false);
            System.out.println();
        }

        // 3. what the method throws is the cause of an InvocationTargetException
        call("a checked exception", true, Thrower.class.getDeclaredMethod("checked"), null);
        call("an unchecked exception", true, Thrower.class.getDeclaredMethod("unchecked"), null);
        call("an error", true, Thrower.class.getDeclaredMethod("error"), null);
        call("an exception of the VM, from six calls in", false, Thrower.class.getDeclaredMethod("deep", int.class), null, 5);
        call("on an object", true, Thrower.class.getDeclaredMethod("onObject"), new Thrower());
        make("in a constructor", Thrower.class.getConstructor(String.class), "why");
        call("an exception of the method that looks like a refusal", true,
                Thrower.class.getDeclaredMethod("illegalArgument"), null);
        call("a NullPointerException in the method", false, Thrower.class.getDeclaredMethod("nullPointer"), null);
        call("a ClassCastException in the method", false, Thrower.class.getDeclaredMethod("classCast"), null);
        call("in a method that calls by reflection itself", true, Thrower.class.getDeclaredMethod("again"), null);
        call("after its finally", true, Thrower.class.getDeclaredMethod("cleans"), null);
        System.out.print("the finally ran: ");
        System.out.println(Thrower.cleaned);

        // 4. the exception that is thrown, and the one it has
        try {
            Thrower.class.getDeclaredMethod("unchecked").invoke(null);
        } catch (InvocationTargetException wrapped) {
            System.out.print("the target is the cause: ");
            System.out.println(wrapped.getTargetException() == wrapped.getCause());
            StackTraceElement[] inner = wrapped.getCause().getStackTrace();
            System.out.print("the cause was thrown in: ");
            System.out.println(inner[0].getMethodName());
            StackTraceElement[] outer = wrapped.getStackTrace();
            System.out.print("the wrapper was thrown under: ");
            System.out.println(outer[outer.length - 1].getMethodName());
        }

        // 5. many calls, each third of which throws
        Method third = Thrower.class.getDeclaredMethod("third", int.class);
        System.out.print("three hundred calls: ");
        System.out.println(rounds(third));

        Runnable lambda = () -> System.out.println("after a lambda");
        lambda.run();

        make("a constructor", LateAgain.class.getConstructor());
        Method twiceAgain = OtherAgain.class.getDeclaredMethod("twice", int.class);
        call("a static method", true, twiceAgain, null, 4);
        call("the method again", true, twiceAgain, null, 5);
        Method brokenAgain = BrokenAgain.class.getDeclaredMethod("twice", int.class);
        call("an initializer that throws", true, brokenAgain, null, 1);
        call("its class after that", false, brokenAgain, null, 1);
        call("a checked exception", true, Thrower.class.getDeclaredMethod("checked"), null);
        call("an error", true, Thrower.class.getDeclaredMethod("error"), null);
        call("on an object", true, Thrower.class.getDeclaredMethod("onObject"), new Thrower());
        make("in a constructor", Thrower.class.getConstructor(String.class), "why");
        call("in a method that calls by reflection itself", true, Thrower.class.getDeclaredMethod("again"), null);
        System.out.print("three hundred calls: ");
        System.out.println(rounds(Thrower.class.getDeclaredMethod("third", int.class)));
    }

    /** The sum of what three hundred calls give, and how many of them threw. */
    static String rounds(Method third) throws Exception {
        int sum = 0;
        int thrown = 0;
        for (int round = 0; round < 300; round++) {
            try {
                sum += (Integer) third.invoke(null, round);
            } catch (InvocationTargetException wrapped) {
                if (wrapped.getCause() instanceof ArithmeticException) {
                    thrown++;
                }
            }
        }
        return String.valueOf(sum).concat(" ").concat(String.valueOf(thrown));
    }
}
