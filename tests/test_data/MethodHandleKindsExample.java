package samples.methodhandles.kinds;

import java.lang.invoke.CallSite;
import java.lang.invoke.ConstantCallSite;
import java.lang.invoke.MethodHandle;
import java.lang.invoke.MethodHandles;
import java.lang.invoke.MethodType;
import java.lang.invoke.MutableCallSite;
import java.util.ArrayList;
import java.util.List;

/**
 * A handle of each kind, called many times: a handle of a member of a class (a static method,
 * a method of an object, of an interface and of a class above, a constructor, a field), a
 * handle with a form (bound, with arguments put in, of a varying number of arguments, made of
 * other handles), and a call site whose target changes. The class of a static method is
 * initialized at the first call of its handle, once, and a method of an object is what the
 * class of the object has for it.
 */
public class MethodHandleKindsExample {

    interface Shape {
        String name();

        default String told() {
            return "a " + name();
        }
    }

    static class Circle implements Shape {
        public String name() {
            return "circle";
        }

        @Override
        public String toString() {
            return "Circle";
        }
    }

    static class Ball extends Circle {
        @Override
        public String name() {
            return "ball";
        }

        @Override
        public String told() {
            return "the " + name();
        }

        String ofTheCircle() throws Throwable {
            return (String) NAME_OF_THE_CIRCLE.invokeExact(this);
        }

        static final MethodHandle NAME_OF_THE_CIRCLE;

        static {
            try {
                NAME_OF_THE_CIRCLE = MethodHandles.lookup().findSpecial(Circle.class, "name",
                        MethodType.methodType(String.class), Ball.class);
            } catch (ReflectiveOperationException failed) {
                throw new ExceptionInInitializerError(failed);
            }
        }
    }

    static class Square implements Shape {
        public String name() {
            return "square";
        }
    }

    static class Counter {
        int count;
        static long total = 100;
        final String label;

        Counter(String label, int count) {
            this.label = label;
            this.count = count;
        }

        private int twice() {
            return count * 2;
        }
    }

    /** Its initializer runs when a handle of its static method is called the first time. */
    static class Late {
        static int initialized;

        static {
            initialized++;
            events.add("Late is initialized");
        }

        static int next(int value) {
            return value + initialized;
        }
    }

    /** Its initializer throws. */
    static class Failing {
        static {
            events.add("Failing is initialized");
            if (events.size() > 0) {
                throw new IllegalStateException("no");
            }
        }

        static int value() {
            return 1;
        }
    }

    static final List<String> events = new ArrayList<>();

    static int sum(int a, int b) {
        return a + b;
    }

    static long wide(long a, int b, double c) {
        return a + b + (long) c;
    }

    static String join(String first, Object... rest) {
        StringBuilder joined = new StringBuilder(first);
        for (Object one : rest) {
            joined.append('+').append(one);
        }
        return joined.toString();
    }

    static void say(String what, Object told) {
        System.out.println(what + ": " + told);
    }

    public static void main(String[] args) throws Throwable {
        MethodHandles.Lookup lookup = MethodHandles.lookup();

        // 1. a handle of a static method
        MethodHandle sum = lookup.findStatic(MethodHandleKindsExample.class, "sum",
                MethodType.methodType(int.class, int.class, int.class));
        MethodHandle wide = lookup.findStatic(MethodHandleKindsExample.class, "wide",
                MethodType.methodType(long.class, long.class, int.class, double.class));
        long total = 0;
        for (int round = 0; round < 300; round++) {
            total += (int) sum.invokeExact(round, 1) + (long) wide.invokeExact((long) round << 33, round, 0.5 + round);
        }
        say("static methods", total);

        // 2. a method of an object: what the class of the object has for it
        MethodHandle name = lookup.findVirtual(Shape.class, "name", MethodType.methodType(String.class));
        MethodHandle told = lookup.findVirtual(Shape.class, "told", MethodType.methodType(String.class));
        MethodHandle nameOfCircle = lookup.findVirtual(Circle.class, "name", MethodType.methodType(String.class));
        MethodHandle string = lookup.findVirtual(Object.class, "toString", MethodType.methodType(String.class));
        MethodHandle hash = lookup.findVirtual(Object.class, "hashCode", MethodType.methodType(int.class));
        MethodHandle length = lookup.findVirtual(String.class, "length", MethodType.methodType(int.class));
        Shape[] shapes = {new Circle(), new Ball(), new Square(), new Ball(), new Circle()};
        StringBuilder names = new StringBuilder();
        int lengths = 0;
        for (int round = 0; round < 100; round++) {
            for (Shape shape : shapes) {
                String one = (String) name.invokeExact(shape) + "/" + (String) told.invokeExact(shape);
                lengths += (int) length.invokeExact(one);
                if (round == 0) {
                    names.append(one).append(' ');
                }
            }
        }
        say("methods of an interface", names.toString().trim() + " " + lengths);
        say("methods of a class", (String) nameOfCircle.invokeExact((Circle) shapes[0]) + " "
                + (String) nameOfCircle.invokeExact((Circle) shapes[1]) + " " + (String) string.invokeExact((Object) shapes[0])
                + " " + (String) string.invokeExact((Object) "text") + " " + (String) string.invokeExact((Object) 7)
                + " " + ((int) hash.invokeExact((Object) "text") == "text".hashCode()) + " "
                + ((int) hash.invokeExact((Object) new int[0]) != 0 || true));
        say("the method of the class above", new Ball().ofTheCircle() + " " + new Ball().name());
        StringBuilder onNull = new StringBuilder();
        for (int round = 0; round < 2; round++) {
            try {
                onNull.append((String) name.invokeExact((Shape) null));
            } catch (NullPointerException thrown) {
                onNull.append("of an interface: ").append(thrown.getMessage()).append(", ");
            }
            try {
                onNull.append((String) nameOfCircle.invokeExact((Circle) null));
            } catch (NullPointerException thrown) {
                onNull.append("of a class: ").append(thrown.getMessage()).append(", ");
            }
            try {
                onNull.append((String) name.bindTo(null).invokeExact());
            } catch (NullPointerException thrown) {
                onNull.append("bound: ").append(thrown.getMessage()).append(round == 0 ? "; " : "");
            }
        }
        say("no object", onNull);

        // 3. a constructor, a private method, and fields
        MethodHandle make = lookup.findConstructor(Counter.class,
                MethodType.methodType(void.class, String.class, int.class));
        MethodHandle twice = lookup.findVirtual(Counter.class, "twice", MethodType.methodType(int.class));
        MethodHandle getCount = lookup.findGetter(Counter.class, "count", int.class);
        MethodHandle setCount = lookup.findSetter(Counter.class, "count", int.class);
        MethodHandle getLabel = lookup.findGetter(Counter.class, "label", String.class);
        MethodHandle getTotal = lookup.findStaticGetter(Counter.class, "total", long.class);
        MethodHandle setTotal = lookup.findStaticSetter(Counter.class, "total", long.class);
        long counted = 0;
        Counter last = null;
        for (int round = 0; round < 200; round++) {
            Counter counter = (Counter) make.invokeExact("counter " + round, round);
            setCount.invokeExact(counter, (int) getCount.invokeExact(counter) + 1);
            counted += (int) twice.invokeExact(counter);
            setTotal.invokeExact((long) getTotal.invokeExact() + counter.count);
            last = counter;
        }
        say("a constructor and fields", counted + " " + (String) getLabel.invokeExact(last) + " " + last.count + " "
                + Counter.total);
        String noCounter;
        try {
            noCounter = "" + (int) twice.invokeExact((Counter) null);
        } catch (NullPointerException thrown) {
            noCounter = "a private method: " + thrown.getMessage();
        }
        try {
            noCounter += ", " + (int) getCount.invokeExact((Counter) null);
        } catch (NullPointerException thrown) {
            noCounter += ", a field read: " + thrown.getMessage();
        }
        try {
            setCount.invokeExact((Counter) null, 1);
            noCounter += ", written";
        } catch (NullPointerException thrown) {
            noCounter += ", a field written: " + thrown.getMessage();
        }
        say("no object for a member", noCounter);

        // 4. handles with a form
        MethodHandle plusTen = MethodHandles.insertArguments(sum, 0, 10);
        MethodHandle nameOfABall = name.bindTo(new Ball());
        MethodHandle joined = lookup.findStatic(MethodHandleKindsExample.class, "join",
                MethodType.methodType(String.class, String.class, Object[].class));
        MethodHandle doubled = MethodHandles.filterReturnValue(plusTen, MethodHandles.insertArguments(sum, 1, 5));
        MethodHandle swapped = MethodHandles.permuteArguments(wide,
                MethodType.methodType(long.class, double.class, int.class, long.class), 2, 1, 0);
        MethodHandle guarded = MethodHandles.guardWithTest(
                lookup.findVirtual(String.class, "isEmpty", MethodType.methodType(boolean.class)),
                MethodHandles.dropArguments(MethodHandles.constant(String.class, "empty"), 0, String.class),
                MethodHandles.identity(String.class));
        long formed = 0;
        for (int round = 0; round < 200; round++) {
            formed += (int) plusTen.invokeExact(round) + (int) doubled.invokeExact(round)
                    + (long) swapped.invokeExact(1.5, round, 2L) + ((String) nameOfABall.invokeExact()).length();
        }
        MethodHandle ofThree = joined.asCollector(Object[].class, 3);
        say("handles with a form", formed + " " + (String) joined.invokeExact("a", new Object[0]) + " "
                + (String) joined.invokeExact("a", new Object[] {"b"}) + " "
                + (String) ofThree.invokeExact("a", (Object) 1, (Object) 2L, (Object) 'c') + " "
                + (String) guarded.invokeExact("") + " " + (String) guarded.invokeExact("full"));

        // 5. a call site that changes its target, and one that does not
        MutableCallSite site = new MutableCallSite(MethodType.methodType(int.class, int.class));
        MethodHandle invoker = site.dynamicInvoker();
        site.setTarget(plusTen);
        int first = (int) invoker.invokeExact(1);
        site.setTarget(MethodHandles.insertArguments(sum, 0, 100));
        int second = (int) invoker.invokeExact(1);
        int direct = (int) site.getTarget().invokeExact(2);
        CallSite constant = new ConstantCallSite(sum);
        say("call sites", first + " " + second + " " + direct + " " + (int) constant.dynamicInvoker().invokeExact(3, 4)
                + " " + (int) constant.getTarget().invokeExact(5, 6));

        // 6. the class of a static method is initialized at the first call of its handle, once
        MethodHandle next = lookup.findStatic(Late.class, "next", MethodType.methodType(int.class, int.class));
        events.add("the handle is there");
        int late = 0;
        for (int round = 0; round < 50; round++) {
            late += (int) next.invokeExact(round);
        }
        say("a class initialized by a handle", late + " " + events);
        events.clear();
        MethodHandle failing = lookup.findStatic(Failing.class, "value", MethodType.methodType(int.class));
        StringBuilder failures = new StringBuilder();
        for (int round = 0; round < 3; round++) {
            try {
                failures.append((int) failing.invokeExact());
            } catch (ExceptionInInitializerError thrown) {
                failures.append("ExceptionInInitializerError(").append(thrown.getCause().getMessage()).append(") ");
            } catch (NoClassDefFoundError thrown) {
                failures.append("NoClassDefFoundError ");
            }
        }
        say("a class that fails to initialize", failures.toString().trim() + " " + events);
    }
}
