package samples.reflection.methodhandlecalls;

import java.lang.invoke.MethodHandle;
import java.lang.invoke.MethodHandles;
import java.lang.invoke.MethodType;
import java.util.concurrent.atomic.AtomicLong;

/**
 * Method handles called many times each. A handle calls what it was made of every time: a
 * static method, a method of the class of the object it is called on, a method of a superclass,
 * a constructor, a method of an object it is bound to, a field. So do the handles a string
 * concatenation is linked to.
 */
public class MethodHandleCallsExample {
    static class Shape {
        int sides() {
            return 0;
        }

        String name() {
            return "shape";
        }
    }

    static class Square extends Shape {
        @Override
        int sides() {
            return 4;
        }

        @Override
        String name() {
            return "square";
        }

        /** The name a shape has, asked of a square: only the class itself may ask. */
        static MethodHandle nameOfAShape() throws Exception {
            return MethodHandles.lookup().findSpecial(
                    Shape.class, "name", MethodType.methodType(String.class), Square.class);
        }
    }

    static class Triangle extends Shape {
        @Override
        int sides() {
            return 3;
        }
    }

    static class Counted {
        static int made;
        final int number;
        long total;

        Counted(int number) {
            this.number = number;
            made++;
        }

        int plus(int more) {
            return number + more;
        }
    }

    static class Late {
        static {
            System.out.println("Late is initialized");
        }

        static int twice(int value) {
            return 2 * value;
        }
    }

    static int twice(int value) {
        return value + value;
    }

    static long mixed(long first, int second, double third, String fourth) {
        return first + second + (long) third + fourth.length();
    }

    static int refuses(int value) {
        if (value % 2 == 1) {
            throw new IllegalStateException("odd " + value);
        }
        return value;
    }

    static MethodHandle itself;

    static int down(int depth) throws Throwable {
        return depth == 0 ? 0 : 1 + (int) itself.invokeExact(depth - 1);
    }

    public static void main(String[] args) throws Throwable {
        MethodHandles.Lookup lookup = MethodHandles.lookup();
        staticMethods(lookup);
        virtualMethods(lookup);
        constructors(lookup);
        boundToAnObject(lookup);
        notInitializedYet(lookup);
        fields(lookup);
        thatThrow(lookup);
        thatCallThemselves(lookup);
        fromManyThreads(lookup);
        throughCollections(lookup);
        concatenations();
    }

    static void staticMethods(MethodHandles.Lookup lookup) throws Throwable {
        MethodHandle twice = lookup.findStatic(MethodHandleCallsExample.class, "twice",
                MethodType.methodType(int.class, int.class));
        long sum = 0;
        for (int i = 0; i < 1000; i++) {
            sum += (int) twice.invokeExact(i);
        }
        MethodHandle mixed = lookup.findStatic(MethodHandleCallsExample.class, "mixed",
                MethodType.methodType(long.class, long.class, int.class, double.class, String.class));
        long mixedSum = 0;
        for (int i = 0; i < 500; i++) {
            mixedSum += (long) mixed.invokeExact(1L << 40, i, i + 0.75, "four");
        }
        System.out.println("a static method, a thousand times: " + sum
                + "; one of four kinds of arguments, five hundred times: " + mixedSum);
    }

    static void virtualMethods(MethodHandles.Lookup lookup) throws Throwable {
        MethodHandle sides = lookup.findVirtual(Shape.class, "sides", MethodType.methodType(int.class));
        MethodHandle name = lookup.findVirtual(Shape.class, "name", MethodType.methodType(String.class));
        Shape[] shapes = {new Shape(), new Square(), new Triangle()};
        int sum = 0;
        StringBuilder names = new StringBuilder();
        for (int i = 0; i < 999; i++) {
            Shape shape = shapes[i % 3];
            sum += (int) sides.invokeExact(shape);
            if (i < 3) {
                names.append((String) name.invokeExact(shape)).append(' ');
            }
        }
        System.out.println("a method of the class of the object, on three classes in turn: " + sum
                + ", named " + names.toString().trim());

        MethodHandle ofAShape = Square.nameOfAShape();
        Square square = new Square();
        StringBuilder asked = new StringBuilder();
        for (int i = 0; i < 100; i++) {
            String told = (String) ofAShape.invokeExact(square);
            if (i == 0 || !told.equals("shape")) {
                asked.append(told);
            }
        }
        System.out.println("the method of the superclass, asked of a square a hundred times: " + asked);
    }

    static void constructors(MethodHandles.Lookup lookup) throws Throwable {
        MethodHandle make = lookup.findConstructor(Counted.class,
                MethodType.methodType(void.class, int.class));
        Counted before = null;
        boolean each = true;
        long numbers = 0;
        for (int i = 0; i < 500; i++) {
            Counted made = (Counted) make.invokeExact(i);
            each &= made != before && made.number == i;
            numbers += made.number;
            before = made;
        }
        System.out.println("a constructor, five hundred times: made " + Counted.made
                + ", each its own " + each + ", numbered up to " + numbers);
    }

    static void boundToAnObject(MethodHandles.Lookup lookup) throws Throwable {
        MethodHandle plus = lookup.findVirtual(Counted.class, "plus",
                MethodType.methodType(int.class, int.class));
        MethodHandle ofSeven = plus.bindTo(new Counted(7));
        MethodHandle ofNine = plus.bindTo(new Counted(9));
        long sum = 0;
        for (int i = 0; i < 1000; i++) {
            sum += (int) ofSeven.invokeExact(i) - (int) ofNine.invokeExact(i);
        }
        System.out.println("two handles bound to an object each, a thousand times: " + sum);
    }

    static void notInitializedYet(MethodHandles.Lookup lookup) throws Throwable {
        MethodHandle twice = lookup.findStatic(Late.class, "twice",
                MethodType.methodType(int.class, int.class));
        System.out.println("a handle of a class that is not initialized is made");
        int sum = 0;
        for (int i = 0; i < 100; i++) {
            sum += (int) twice.invokeExact(i);
        }
        System.out.println("and called a hundred times: " + sum);
    }

    static void fields(MethodHandles.Lookup lookup) throws Throwable {
        MethodHandle get = lookup.findGetter(Counted.class, "total", long.class);
        MethodHandle set = lookup.findSetter(Counted.class, "total", long.class);
        Counted counted = new Counted(1);
        for (int i = 0; i < 300; i++) {
            set.invokeExact(counted, (long) get.invokeExact(counted) + (1L << 33) + i);
        }
        System.out.println("a field read and written three hundred times: " + counted.total);
    }

    static void thatThrow(MethodHandles.Lookup lookup) throws Throwable {
        MethodHandle refuses = lookup.findStatic(MethodHandleCallsExample.class, "refuses",
                MethodType.methodType(int.class, int.class));
        int returned = 0;
        int thrown = 0;
        String last = "";
        for (int i = 0; i < 200; i++) {
            try {
                returned += (int) refuses.invokeExact(i);
            } catch (IllegalStateException e) {
                thrown++;
                last = e.getMessage();
            }
        }
        System.out.println("a method that throws every other time: returned " + returned
                + ", threw " + thrown + " times, the last " + last);
    }

    static void thatCallThemselves(MethodHandles.Lookup lookup) throws Throwable {
        itself = lookup.findStatic(MethodHandleCallsExample.class, "down",
                MethodType.methodType(int.class, int.class));
        int sum = 0;
        for (int i = 0; i < 20; i++) {
            sum += (int) itself.invokeExact(40);
        }
        System.out.println("a handle that its own method calls, forty deep, twenty times: " + sum);
    }

    static void fromManyThreads(MethodHandles.Lookup lookup) throws Throwable {
        MethodHandle twice = lookup.findStatic(MethodHandleCallsExample.class, "twice",
                MethodType.methodType(int.class, int.class));
        MethodHandle sides = lookup.findVirtual(Shape.class, "sides", MethodType.methodType(int.class));
        AtomicLong sum = new AtomicLong();
        AtomicLong failed = new AtomicLong();
        Thread[] threads = new Thread[4];
        for (int number = 0; number < threads.length; number++) {
            Shape shape = number % 2 == 0 ? new Square() : new Triangle();
            threads[number] = new Thread(() -> {
                try {
                    long mine = 0;
                    for (int i = 0; i < 500; i++) {
                        mine += (int) twice.invokeExact(i) + (int) sides.invokeExact(shape);
                    }
                    sum.addAndGet(mine);
                } catch (Throwable e) {
                    failed.incrementAndGet();
                }
            });
            threads[number].start();
        }
        for (Thread thread : threads) {
            thread.join();
        }
        System.out.println("two handles called by four threads at once: " + sum.get()
                + ", failed " + failed.get());
    }

    static void throughCollections(MethodHandles.Lookup lookup) throws Throwable {
        MethodHandle plus = lookup.findVirtual(Counted.class, "plus",
                MethodType.methodType(int.class, int.class));
        MethodHandle kept = plus.bindTo(new Counted(100));
        long sum = 0;
        for (int round = 0; round < 5; round++) {
            // handles that are made, called and dropped, with the objects they are bound to
            for (int i = 0; i < 60; i++) {
                MethodHandle dropped = plus.bindTo(new Counted(i));
                sum += (int) dropped.invokeExact(round);
            }
            System.gc();
            sum += (int) kept.invokeExact(round) + (int) plus.invokeExact(new Counted(round), 1);
        }
        System.out.println("handles made and dropped between collections, and one kept: " + sum);
    }

    static void concatenations() {
        long lengths = 0;
        int hash = 0;
        String text = "";
        Object none = null;
        Shape shape = new Square();
        for (int i = 0; i < 300; i++) {
            text = "a" + i;
            String longer = text + '-' + (i * 1_000_000_007L) + (i % 2 == 0) + (i / 4.0) + none
                    + shape.name() + (char) ('a' + i % 26);
            lengths += text.length() + longer.length();
            hash = 31 * hash + longer.hashCode();
        }
        System.out.println("strings put together three hundred times: " + lengths + " " + hash
                + ", the last " + text);
    }
}
