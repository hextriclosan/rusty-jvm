package samples.reflection.accessflags;

import java.lang.reflect.Constructor;
import java.lang.reflect.Method;
import java.lang.reflect.Modifier;
import java.lang.reflect.Parameter;
import java.util.Arrays;
import java.util.Comparator;
import java.util.List;

/**
 * The flags of classes, fields, methods, constructors and parameters as {@code accessFlags()}
 * gives them. What a flag means depends on the version of the class file: this class is compiled
 * for Java 16, the last release whose class files have the flag of {@code strictfp}.
 *
 * <p>The source names no {@code AccessFlag}, which is of Java 20.
 */
public class AccessFlagsOfReflectionExample {
    protected static volatile int counter;
    private final transient String name;

    public AccessFlagsOfReflectionExample() {
        this("none");
    }

    AccessFlagsOfReflectionExample(String name) {
        this.name = name;
    }

    public strictfp double half(double value) {
        return value / 2;
    }

    protected static synchronized void count(int... steps) {
        counter += steps.length;
    }

    private String name() {
        return name;
    }

    private interface Shape {
        double area();

        default String describe() {
            return "a shape";
        }
    }

    protected abstract static class Base {
        abstract void run() throws Exception;
    }

    static class Plain { }

    private enum Color { RED, GREEN }

    private @interface Mark { }

    private static final class Bridge implements Comparator<String> {
        @Override
        public int compare(String first, String second) {
            return first.compareTo(second);
        }
    }

    public static void main(String[] args) throws Exception {
        for (Class<?> type : List.of(AccessFlagsOfReflectionExample.class, Shape.class, Base.class,
                Color.class, Mark.class, Bridge.class)) {
            print(type);
        }

        // of classes that the JDK has, whose class files are of its own release
        print(Runnable.class);
        System.out.println(flags(Thread.class.getMethod("onSpinWait")));
        System.out.println(flags(String.class.getMethod("join", CharSequence.class, CharSequence[].class)));

        // a class with no class file
        for (Class<?> type : List.of(int.class, void.class, int[].class, String[][].class, Color[].class)) {
            System.out.println(type + ": " + flags(type));
        }

        for (Class<?> type : List.of(int[].class, Shape[].class, Base[][].class, Color[].class, Plain[].class)) {
            System.out.println(type.getSimpleName() + ": " + Modifier.toString(type.getModifiers()));
        }

        // of a class that the VM makes while the program runs
        Runnable lambda = () -> { };
        System.out.println("a method of a lambda: " + flags(lambda.getClass().getMethod("run")));
    }

    private static void print(Class<?> type) throws Exception {
        System.out.println(type.getName() + ": " + flags(type));
        Arrays.stream(type.getDeclaredFields()).sorted(Comparator.comparing(f -> f.getName()))
                .forEach(field -> System.out.println("  " + field.getName() + ": " + flags(field)));
        for (Constructor<?> constructor : sorted(type.getDeclaredConstructors())) {
            System.out.println("  " + constructor + ": " + flags(constructor));
        }
        for (Method method : sorted(type.getDeclaredMethods())) {
            // the methods that javac makes for the lambdas of this class
            if (method.getName().startsWith("lambda$")) {
                continue;
            }
            System.out.println("  " + method + ": " + flags(method));
            for (Parameter parameter : method.getParameters()) {
                System.out.println("    " + parameter + ": " + flags(parameter));
            }
        }
    }

    private static <T> T[] sorted(T[] members) {
        Arrays.sort(members, Comparator.comparing(Object::toString));
        return members;
    }

    /** {@code accessFlags()} of {@code member}, which the release that this is compiled for has not. */
    private static Object flags(Object member) {
        try {
            for (Class<?> type = member.getClass(); type != null; type = type.getSuperclass()) {
                for (Method method : type.getMethods()) {
                    if (method.getName().equals("accessFlags")) {
                        return method.invoke(member);
                    }
                }
            }
            return "no accessFlags()";
        } catch (ReflectiveOperationException e) {
            return e + " " + e.getCause();
        }
    }
}
