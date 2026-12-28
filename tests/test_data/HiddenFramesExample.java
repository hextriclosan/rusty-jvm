package samples.exceptions.stacktrace.hidden;

import java.lang.invoke.MethodHandle;
import java.lang.invoke.MethodHandles;
import java.lang.invoke.MethodType;
import java.lang.reflect.Constructor;
import java.lang.reflect.Method;
import java.util.List;
import java.util.function.Function;
import java.util.function.Supplier;

/**
 * The frames that a stack trace leaves out: those of the classes that the JDK makes while a
 * program runs, for a lambda and for a method handle, and those of the methods of the JDK that
 * are marked as hidden. A stack trace shows the code that a programmer wrote.
 *
 * <p>The JDK goes by this itself. When a method called by reflection is given a wrong
 * argument, a conversion inside the JDK fails, and the JDK reads the stack trace of that
 * failure to tell it from a failure of the method.
 */
public class HiddenFramesExample {

    /** The methods on the stack, the newest first, down to {@code main} or to the run of a thread. */
    static String where() {
        StringBuilder frames = new StringBuilder();
        for (StackTraceElement frame : new Throwable().getStackTrace()) {
            String type = frame.getClassName();
            if (frames.length() > 0) {
                frames.append(" < ");
            }
            frames.append(type.substring(type.lastIndexOf('.') + 1)).append('.').append(frame.getMethodName());
        }
        return frames.toString();
    }

    static String here() {
        return where();
    }

    String onObject(String text) {
        return where();
    }

    static int twice(int value) {
        return 2 * value;
    }

    static String text(String value) {
        return value;
    }

    final int size;

    public HiddenFramesExample() {
        this(0);
    }

    public HiddenFramesExample(int size) {
        this.size = size;
    }

    static void say(String what, String told) {
        System.out.print(what);
        System.out.print(": ");
        System.out.println(told);
    }

    static String call(Method method, Object... arguments) {
        try {
            return String.valueOf(method.invoke(null, arguments));
        } catch (Throwable thrown) {
            return told(thrown);
        }
    }

    static String make(Constructor<?> constructor, Object... arguments) {
        try {
            return String.valueOf(((HiddenFramesExample) constructor.newInstance(arguments)).size);
        } catch (Throwable thrown) {
            return told(thrown);
        }
    }

    /** The class of an exception, with its words where the JDK has plain ones. */
    static String told(Throwable thrown) {
        String name = thrown.getClass().getSimpleName();
        boolean plain = thrown instanceof IllegalArgumentException && !(thrown.getCause() instanceof NullPointerException);
        return plain ? name + " (" + thrown.getMessage() + ")" : name;
    }

    static int depth(int levels, Supplier<Integer> bottom) {
        return levels == 0 ? bottom.get() : depth(levels - 1, bottom);
    }

    public static void main(String[] args) throws Throwable {
        // 1. the class of a lambda has no frame, the method of its body has one
        Supplier<String> lambda = () -> where();
        say("in a lambda", lambda.get());
        Supplier<String> reference = HiddenFramesExample::here;
        say("by a method reference", reference.get());
        Function<String, String> nested = text -> ((Supplier<String>) () -> where()).get();
        say("in a lambda in a lambda", nested.apply("text"));
        StringBuilder each = new StringBuilder();
        List.of(1).forEach(element -> each.append(where()));
        say("in a lambda that the JDK calls", each.toString());

        // 2. a call by a method handle has no frames of its own
        MethodHandles.Lookup lookup = MethodHandles.lookup();
        MethodHandle handle = lookup.findStatic(HiddenFramesExample.class, "here", MethodType.methodType(String.class));
        say("by a handle, exactly", (String) handle.invokeExact());
        say("by a handle, converted", String.valueOf((Object) handle.invoke()));
        MethodHandle bound = lookup
                .findVirtual(HiddenFramesExample.class, "onObject", MethodType.methodType(String.class, String.class))
                .bindTo(new HiddenFramesExample());
        say("by a bound handle", (String) bound.invokeExact("text"));
        say("by a handle with an argument dropped",
                (String) MethodHandles.dropArguments(handle, 0, int.class).invokeExact(7));

        // 3. a call by reflection shows Method.invoke and the accessor, and not what is below
        Method here = HiddenFramesExample.class.getDeclaredMethod("here");
        say("by reflection", (String) here.invoke(null));

        // 4. a thread starts in Thread.run
        String[] inThread = new String[1];
        Thread thread = new Thread(() -> inThread[0] = where());
        thread.start();
        thread.join();
        say("in a thread", inThread[0]);

        // 5. the stack of a thread has the same frames
        Supplier<Integer> frames = () -> Thread.currentThread().getStackTrace().length;
        Supplier<Integer> thrown = () -> new Throwable().getStackTrace().length;
        say("frames of a thread and of a throwable, in a lambda ten calls in",
                depth(10, frames) + " " + depth(10, thrown));

        // 6. a class that the JDK makes is of the module of the class it is made for
        say("the class of a lambda of the program is in its module",
                String.valueOf(lambda.getClass().getModule() == HiddenFramesExample.class.getModule()));
        say("the class of a lambda of the JDK is in", Function.identity().getClass().getModule().getName());

        // 7. so the JDK tells an argument that it refused from a failure of the method
        Method twice = HiddenFramesExample.class.getDeclaredMethod("twice", int.class);
        Method text = HiddenFramesExample.class.getDeclaredMethod("text", String.class);
        say("an int for an int, a short for an int", call(twice, 21) + " " + call(twice, (short) 21));
        say("a long, a String and nothing for an int",
                call(twice, 21L) + ", " + call(twice, "21") + ", " + call(twice, (Object) null));
        say("an Integer for a String", call(text, 21));
        Constructor<?> constructor = HiddenFramesExample.class.getConstructor(int.class);
        say("a constructor with an int, a long and a String",
                make(constructor, 5) + ", " + make(constructor, 5L) + ", " + make(constructor, "5"));
        int refused = 0;
        for (int round = 0; round < 300; round++) {
            Object argument = round % 3 == 0 ? (Object) "text" : (Object) round;
            if (call(twice, argument).startsWith("IllegalArgumentException")) {
                refused++;
            }
        }
        say("of three hundred calls, refused", String.valueOf(refused));
    }
}
