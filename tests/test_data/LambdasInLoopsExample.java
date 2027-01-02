package samples.javacore.invokedynamic.lambdasinloops;

import java.io.ByteArrayInputStream;
import java.io.ByteArrayOutputStream;
import java.io.ObjectInputStream;
import java.io.ObjectOutputStream;
import java.io.Serializable;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.List;
import java.util.concurrent.CyclicBarrier;
import java.util.function.Function;
import java.util.function.IntFunction;
import java.util.function.IntUnaryOperator;
import java.util.function.LongSupplier;
import java.util.function.Supplier;

/**
 * Lambdas and method references that are made many times at one place: of each shape that their call
 * site can have, in methods that get hot.
 */
public class LambdasInLoopsExample {
    private static final int ROUNDS = 30_000;

    interface Counted {
    }

    interface SerializableSupplier extends Supplier<String>, Serializable {
    }

    interface OfAll {
        String tell();
    }

    record Point(int x, int y) {
    }

    private final int base;

    LambdasInLoopsExample(int base) {
        this.base = base;
    }

    public static void main(String[] args) throws Exception {
        nothingCaptured();
        capturedNumbers();
        capturedOfEachType();
        capturedThis();
        constructors();
        insideSmallMethods();
        nullReceiver();
        serializable();
        keptThroughCollections();
        linkedByManyThreads();
    }

    private static IntUnaryOperator twice() {
        return x -> x + x;
    }

    private static IntUnaryOperator adds(int number) {
        return x -> x + number;
    }

    private static LongSupplier sum(long first, int second, double third) {
        return () -> first + second + (long) third;
    }

    private static void nothingCaptured() {
        IntUnaryOperator first = twice();
        long sum = 0;
        boolean same = true;
        for (int i = 0; i < ROUNDS; i++) {
            IntUnaryOperator again = twice();
            same &= again == first;
            sum += again.applyAsInt(i);
        }
        System.out.println("nothing captured: one object " + same + ", sum " + sum);
    }

    private static void capturedNumbers() {
        long sum = 0;
        boolean differ = true;
        IntUnaryOperator last = null;
        for (int i = 0; i < ROUNDS; i++) {
            IntUnaryOperator made = adds(i);
            differ &= made != last;
            last = made;
            sum += made.applyAsInt(1) + sum(1L << 33, -i, i + 0.5).getAsLong();
        }
        System.out.println("captured numbers: new objects " + differ + ", sum " + sum);
    }

    private static OfAll all(boolean z, byte b, short s, char c, int i, long l, float f, double d, String text,
                             int[] array) {
        return () -> z + " " + b + " " + s + " " + c + " " + i + " " + l + " " + f + " " + d + " " + text + " "
                + Arrays.toString(array);
    }

    private static void capturedOfEachType() {
        int hash = 0;
        String last = "";
        for (int i = 0; i < 3_000; i++) {
            int[] array = {i, -i};
            OfAll made = all((i & 1) == 0, (byte) i, (short) (i * 77), (char) ('a' + i % 26), -i, (long) i << 40,
                    i / 4f, i / 8.0, i % 3 == 0 ? null : "text", array);
            last = made.tell();
            hash = 31 * hash + last.hashCode();
        }
        System.out.println("captured of each type: " + last + ", hash " + hash);
    }

    private IntUnaryOperator addsBase() {
        return x -> x + base;
    }

    private IntUnaryOperator byAReference() {
        return this::scaled;
    }

    private int scaled(int x) {
        return x * base;
    }

    private static void capturedThis() {
        LambdasInLoopsExample[] objects = {new LambdasInLoopsExample(3), new LambdasInLoopsExample(-5)};
        long sum = 0;
        for (int i = 0; i < ROUNDS; i++) {
            LambdasInLoopsExample object = objects[i & 1];
            sum += object.addsBase().applyAsInt(i) * 3L + object.byAReference().applyAsInt(i);
        }
        System.out.println("captured this: " + sum);
    }

    private static void constructors() {
        long sum = 0;
        int lengths = 0;
        for (int i = 0; i < ROUNDS; i++) {
            java.util.function.BiFunction<Integer, Integer, Point> make = Point::new;
            Point point = make.apply(i, i + 1);
            sum += (long) point.x() * point.y();
            IntFunction<String[]> arrays = String[]::new;
            lengths += arrays.apply(i % 5).length;
        }
        System.out.println("constructors: " + sum + " " + lengths);
    }

    private static int apply(IntUnaryOperator operator, int to) {
        return operator.applyAsInt(to);
    }

    private static int throughSmallMethods(int i) {
        return apply(adds(i), apply(twice(), i));
    }

    private static void insideSmallMethods() {
        long sum = 0;
        for (int i = 0; i < ROUNDS; i++) {
            sum += throughSmallMethods(i);
        }
        System.out.println("inside small methods: " + sum);
    }

    private static Supplier<String> lengthOf(String text) {
        return text::trim;
    }

    private static void nullReceiver() {
        int lengths = 0;
        int thrown = 0;
        for (int i = 0; i < 3_000; i++) {
            try {
                lengths += lengthOf(i % 100 == 99 ? null : " text ").get().length();
            } catch (NullPointerException e) {
                thrown++;
            }
        }
        System.out.println("a null receiver: " + lengths + " " + thrown);
    }

    private static SerializableSupplier serializableOf(String text, int number) {
        return (SerializableSupplier & Counted) () -> text + number;
    }

    private static void serializable() throws Exception {
        SerializableSupplier supplier = null;
        boolean counted = true;
        for (int i = 0; i < 3_000; i++) {
            supplier = serializableOf("number ", i);
            counted &= supplier instanceof Counted;
        }
        ByteArrayOutputStream bytes = new ByteArrayOutputStream();
        try (ObjectOutputStream out = new ObjectOutputStream(bytes)) {
            out.writeObject(supplier);
        }
        try (ObjectInputStream in = new ObjectInputStream(new ByteArrayInputStream(bytes.toByteArray()))) {
            System.out.println("serializable: " + counted + ", " + ((Supplier<?>) in.readObject()).get());
        }
    }

    private static Supplier<int[]> holds(int[] array, long number) {
        return () -> new int[]{array[0], array.length, (int) number};
    }

    private static void keptThroughCollections() {
        List<Supplier<int[]>> kept = new ArrayList<>();
        for (int i = 0; i < ROUNDS; i++) {
            int[] array = new int[200];
            array[0] = i;
            Supplier<int[]> made = holds(array, i * 2L);
            if (i % 100 == 0) {
                kept.add(made);
            }
        }
        System.gc();
        long sum = 0;
        for (Supplier<int[]> supplier : kept) {
            int[] held = supplier.get();
            sum += held[0] + held[1] + held[2];
        }
        System.out.println("kept through collections: " + kept.size() + " " + sum);
    }

    private static Supplier<String> late() {
        return () -> "late";
    }

    private static Function<String, String> lateOf(String before) {
        return text -> before + text;
    }

    private static void linkedByManyThreads() throws Exception {
        int count = 8;
        Object[] found = new Object[count];
        String[] told = new String[count];
        CyclicBarrier together = new CyclicBarrier(count);
        Thread[] threads = new Thread[count];
        for (int i = 0; i < count; i++) {
            int number = i;
            threads[i] = new Thread(() -> {
                try {
                    together.await();
                } catch (Exception e) {
                    throw new IllegalStateException(e);
                }
                found[number] = late();
                told[number] = lateOf("thread " + number + " is ").apply(late().get());
            });
            threads[i].start();
        }
        for (Thread thread : threads) {
            thread.join();
        }
        boolean same = true;
        for (Object each : found) {
            same &= each == found[0];
        }
        System.out.println("linked by many threads: one object " + same + ", " + told[0] + ", " + told[7]);
    }
}
