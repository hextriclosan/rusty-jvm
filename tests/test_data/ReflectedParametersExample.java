package samples.reflection.parameters;

import java.lang.annotation.Annotation;
import java.lang.annotation.ElementType;
import java.lang.annotation.Retention;
import java.lang.annotation.RetentionPolicy;
import java.lang.annotation.Target;
import java.lang.reflect.Constructor;
import java.lang.reflect.Executable;
import java.lang.reflect.Method;
import java.lang.reflect.Parameter;
import java.util.Arrays;
import java.util.Comparator;
import java.util.List;
import java.util.function.BiFunction;

// Compiled with -parameters: see build.rs.
public class ReflectedParametersExample {
    @Retention(RetentionPolicy.RUNTIME)
    @Target(ElementType.PARAMETER)
    @interface Named {
        String value();

        int order() default 1;
    }

    @Retention(RetentionPolicy.RUNTIME)
    @Target(ElementType.PARAMETER)
    @interface Checked {
    }

    @Retention(RetentionPolicy.CLASS)
    @Target(ElementType.PARAMETER)
    @interface Unseen {
    }

    static class Plugin {
        // a long and a double take two entries each in the constant pool of the class
        long before = 1L;
        double after = 2.0;

        Plugin() {
        }

        Plugin(@Named("name") String name, final int size, @Checked @Named(value = "tags", order = 3) List<String> tags) {
        }

        void nothing() {
        }

        void plain(int first, long second, String third) {
        }

        static String join(@Checked String left, String right, @Named("rest") Object... rest) {
            return left + right + rest.length;
        }

        void unseen(@Unseen int value) {
        }
    }

    class Inner {
        Inner(@Named("inner") String text) {
        }
    }

    enum Level {
        LOW, HIGH;

        static Level of(@Checked String name) {
            return valueOf(name);
        }
    }

    record Point(@Named("x") int x, int y) {
    }

    interface Shape {
        double area(@Named("scale") double scale);
    }

    static void show(Class<?> type) {
        System.out.println(type.getSimpleName());
        Constructor<?>[] constructors = type.getDeclaredConstructors();
        Method[] methods = type.getDeclaredMethods();
        Arrays.sort(constructors, Comparator.comparing(Constructor::toString));
        Arrays.sort(methods, Comparator.comparing(Method::toString));
        for (Constructor<?> constructor : constructors) {
            show(constructor);
        }
        for (Method method : methods) {
            show(method);
        }
    }

    static void show(Executable executable) {
        System.out.println("  " + executable);
        for (Parameter parameter : executable.getParameters()) {
            System.out.println("    " + parameter
                    + " named=" + parameter.isNamePresent()
                    + " modifiers=" + parameter.getModifiers()
                    + " implicit=" + parameter.isImplicit()
                    + " synthetic=" + parameter.isSynthetic()
                    + " varargs=" + parameter.isVarArgs()
                    + " type=" + parameter.getParameterizedType());
            Named named = parameter.getAnnotation(Named.class);
            if (named != null) {
                System.out.println("      " + named.value() + " " + named.order());
            }
        }
        for (Annotation[] annotations : executable.getParameterAnnotations()) {
            System.out.println("    " + Arrays.toString(annotations));
        }
    }

    public static void main(String[] args) throws Exception {
        show(Plugin.class);
        show(Inner.class);
        show(Level.class);
        show(Point.class);
        show(Shape.class);

        // a class of the JDK, which is compiled without -parameters
        show(String.class.getMethod("substring", int.class, int.class));

        // the class of a lambda names nothing
        BiFunction<String, String, String> lambda = (a, b) -> a + b;
        Method apply = lambda.getClass().getMethod("apply", Object.class, Object.class);
        System.out.println(Arrays.toString(apply.getParameters()));

        System.out.println(Plugin.join("a", "b", 1, 2));
    }
}
