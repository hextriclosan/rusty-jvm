package samples.reflection.dispatch;

import java.lang.invoke.MethodHandle;
import java.lang.invoke.MethodHandles;
import java.lang.invoke.MethodType;
import java.lang.reflect.Constructor;
import java.lang.reflect.Method;

/**
 * A method called by reflection, or by a handle, runs what the class of the object has for it,
 * as a call written in the program does: the method of a subclass that overrides it, the one a
 * class has for a method of its interface, the default of the interface. A private, a final and
 * a static method run as they are.
 *
 * The first part runs before anything of {@code java.lang.invoke} is used, and puts no strings
 * together with {@code +}: the JDK calls a method by a native of the VM then, and by method
 * handles after.
 */
public class ReflectionDispatchExample {
    interface Named {
        String title();

        default String greeting() {
            return "hello from ".concat(title());
        }

        String label();

        default String welcome() {
            return "welcome to " + label();
        }
    }

    abstract static class Shape {
        static int made;

        Shape() {
            made++;
        }

        public String name() {
            return "shape";
        }

        public abstract int corners();

        public final String fixed() {
            return "fixed in Shape";
        }

        private String secret() {
            return "secret of Shape";
        }

        public static int count() {
            return made;
        }

        public long plus(int first, long second) {
            return corners() + first + second;
        }

        public String kind() {
            return "a shape";
        }

        public abstract int sides();

        public final String still() {
            return "still in Shape";
        }

        private String hidden() {
            return "hidden in Shape";
        }

        public static int total() {
            return made * 10;
        }
    }

    static class Square extends Shape implements Named {
        final int side;

        public Square(int side) {
            this.side = side;
        }

        @Override
        public String name() {
            return "square";
        }

        @Override
        public int corners() {
            return 4;
        }

        private String secret() {
            return "secret of Square";
        }

        @Override
        public String title() {
            return "a square of ".concat(String.valueOf(side));
        }

        @Override
        public String toString() {
            return "Square[".concat(String.valueOf(side)).concat("]");
        }

        @Override
        public String kind() {
            return "a square";
        }

        @Override
        public int sides() {
            return 4;
        }

        private String hidden() {
            return "hidden in Square";
        }

        @Override
        public String label() {
            return "square " + side;
        }
    }

    static class Triangle extends Shape implements Named {
        @Override
        public int corners() {
            return 3;
        }

        @Override
        public String title() {
            return "a triangle";
        }

        @Override
        public String greeting() {
            return "a triangle greets";
        }

        @Override
        public int sides() {
            return 3;
        }

        @Override
        public String label() {
            return "triangle";
        }

        @Override
        public String welcome() {
            return "a triangle welcomes";
        }
    }

    /** A line of what is called and what came back, put together without {@code +}. */
    static void say(String what, Object... came) {
        StringBuilder line = new StringBuilder(what).append(':');
        for (Object one : came) {
            line.append(' ').append(one);
        }
        System.out.println(line);
    }

    public static void main(String[] args) throws Throwable {
        Square square = new Square(2);
        Triangle triangle = new Triangle();
        byTheFirstAccessor(square, triangle);

        // from here on java.lang.invoke is in use
        Runnable first = () -> System.out.println("a lambda has run");
        first.run();
        byTheAccessorOfHandles(square, triangle);
        byHandles(square, triangle);
    }

    static void byTheFirstAccessor(Square square, Triangle triangle) throws Exception {
        Method name = Shape.class.getMethod("name");
        say("a method a subclass overrides", name.invoke(square), name.invoke(triangle));
        Method corners = Shape.class.getMethod("corners");
        say("an abstract method", corners.invoke(square), corners.invoke(triangle));
        Method title = Named.class.getMethod("title");
        say("a method of an interface", title.invoke(square), title.invoke(triangle));
        Method greeting = Named.class.getMethod("greeting");
        say("its default, and a class that has its own", greeting.invoke(square),
                greeting.invoke(triangle));
        Method fixed = Shape.class.getMethod("fixed");
        say("a final method", fixed.invoke(square));
        Method secret = Shape.class.getDeclaredMethod("secret");
        secret.setAccessible(true);
        say("a private method, of the class asked", secret.invoke(square));
        Method count = Shape.class.getMethod("count");
        say("a static method, with no object and with one", count.invoke(null),
                count.invoke(triangle));
        Method plus = Shape.class.getMethod("plus", int.class, long.class);
        say("arguments, and what the class of the object has", plus.invoke(square, 10, 100L),
                plus.invoke(triangle, -10, 1L << 40));
        Method text = Object.class.getMethod("toString");
        say("a method of Object", text.invoke(square));
        Constructor<Square> make = Square.class.getConstructor(int.class);
        Square made = make.newInstance(7);
        say("a constructor", made, name.invoke(made), count.invoke(null));
        long sum = 0;
        for (int i = 0; i < 300; i++) {
            Shape shape = i % 2 == 0 ? square : triangle;
            sum += (int) corners.invoke(shape) + (long) plus.invoke(shape, i, 1L);
        }
        say("three hundred calls on two classes in turn", sum);
    }

    static void byTheAccessorOfHandles(Square square, Triangle triangle) throws Exception {
        Method kind = Shape.class.getMethod("kind");
        System.out.println("a method a subclass overrides: " + kind.invoke(square) + " "
                + kind.invoke(triangle));
        Method sides = Shape.class.getMethod("sides");
        System.out.println("an abstract method: " + sides.invoke(square) + " "
                + sides.invoke(triangle));
        Method label = Named.class.getMethod("label");
        System.out.println("a method of an interface: " + label.invoke(square) + " "
                + label.invoke(triangle));
        Method welcome = Named.class.getMethod("welcome");
        System.out.println("its default, and a class that has its own: " + welcome.invoke(square)
                + " " + welcome.invoke(triangle));
        Method still = Shape.class.getMethod("still");
        System.out.println("a final method: " + still.invoke(triangle));
        Method hidden = Shape.class.getDeclaredMethod("hidden");
        hidden.setAccessible(true);
        System.out.println("a private method, of the class asked: " + hidden.invoke(square));
        Method total = Shape.class.getMethod("total");
        System.out.println("a static method, with no object and with one: " + total.invoke(null)
                + " " + total.invoke(square));
        Method hash = Object.class.getMethod("equals", Object.class);
        System.out.println("a method of Object: " + hash.invoke(square, square) + " "
                + hash.invoke(square, triangle));
        long sum = 0;
        for (int i = 0; i < 300; i++) {
            Shape shape = i % 2 == 0 ? square : triangle;
            sum += (int) sides.invoke(shape) + ((String) label.invoke(shape)).length();
        }
        System.out.println("three hundred calls on two classes in turn: " + sum);
    }

    static void byHandles(Square square, Triangle triangle) throws Throwable {
        MethodHandles.Lookup lookup = MethodHandles.lookup();
        MethodHandle label = lookup.findVirtual(Named.class, "label",
                MethodType.methodType(String.class));
        System.out.println("a handle of a method of an interface: "
                + (String) label.invokeExact((Named) square) + " "
                + (String) label.invokeExact((Named) triangle));
        MethodHandle welcome = lookup.findVirtual(Named.class, "welcome",
                MethodType.methodType(String.class));
        System.out.println("of its default, and a class that has its own: "
                + (String) welcome.invokeExact((Named) square) + " "
                + (String) welcome.invokeExact((Named) triangle));
        MethodHandle title = lookup.unreflect(Named.class.getMethod("title"));
        System.out.println("a handle made of a Method of an interface: "
                + (String) title.invokeExact((Named) square));
        MethodHandle sides = lookup.findVirtual(Shape.class, "sides",
                MethodType.methodType(int.class));
        int sum = 0;
        for (int i = 0; i < 300; i++) {
            Named named = i % 2 == 0 ? square : triangle;
            Shape shape = i % 2 == 0 ? triangle : square;
            sum += ((String) label.invokeExact(named)).length() + (int) sides.invokeExact(shape);
        }
        System.out.println("three hundred calls of two handles on two classes in turn: " + sum);
    }
}
