package samples.concurrency.varhandlecallsites;

import java.lang.invoke.MethodHandles;
import java.lang.invoke.VarHandle;
import java.lang.invoke.WrongMethodTypeException;
import java.util.concurrent.atomic.AtomicBoolean;
import java.util.concurrent.atomic.AtomicReference;

/**
 * Calls of a VarHandle from many places in the code, each with its own types: a call takes its
 * arguments and gives its result as the place where it is written has them, whatever the types
 * of the handle are, and does so each time it runs.
 */
public class VarHandleCallSitesExample {

    static class Cell {
        volatile int count = 1;
        volatile long total = 2;
        volatile double ratio = 0.5;
        volatile Object held = "held";
        volatile String name = "name";
        volatile Number number = 7;
    }

    static volatile int shared = 100;
    static volatile String label = "label";

    static final VarHandle COUNT;
    static final VarHandle TOTAL;
    static final VarHandle RATIO;
    static final VarHandle HELD;
    static final VarHandle NAME;
    static final VarHandle NUMBER;
    static final VarHandle SHARED;
    static final VarHandle LABEL;
    static final VarHandle INTS = MethodHandles.arrayElementVarHandle(int[].class);
    static final VarHandle TEXTS = MethodHandles.arrayElementVarHandle(String[].class);

    static {
        try {
            MethodHandles.Lookup lookup = MethodHandles.lookup();
            COUNT = lookup.findVarHandle(Cell.class, "count", int.class);
            TOTAL = lookup.findVarHandle(Cell.class, "total", long.class);
            RATIO = lookup.findVarHandle(Cell.class, "ratio", double.class);
            HELD = lookup.findVarHandle(Cell.class, "held", Object.class);
            NAME = lookup.findVarHandle(Cell.class, "name", String.class);
            NUMBER = lookup.findVarHandle(Cell.class, "number", Number.class);
            SHARED = lookup.findStaticVarHandle(VarHandleCallSitesExample.class, "shared", int.class);
            LABEL = lookup.findStaticVarHandle(VarHandleCallSitesExample.class, "label", String.class);
        } catch (ReflectiveOperationException failed) {
            throw new ExceptionInInitializerError(failed);
        }
    }

    static void say(String what, Object told) {
        System.out.println(what + ": " + told);
    }

    static String refused(Runnable call) {
        try {
            call.run();
            return "taken";
        } catch (WrongMethodTypeException wrong) {
            return "WrongMethodTypeException (" + wrong.getMessage() + ")";
        } catch (ClassCastException wrong) {
            return "ClassCastException";
        } catch (NullPointerException wrong) {
            return "NullPointerException";
        }
    }

    public static void main(String[] args) {
        Cell cell = new Cell();

        // 1. one handle, calls with the types of the handle
        say("read as it is", (int) COUNT.get(cell) + " " + (long) TOTAL.get(cell) + " " + (double) RATIO.get(cell) + " "
                + (Object) HELD.get(cell) + " " + (String) NAME.get(cell));
        COUNT.set(cell, 5);
        TOTAL.set(cell, 1L << 40);
        RATIO.set(cell, -2.25);
        NAME.set(cell, "renamed");
        say("written as it is", cell.count + " " + cell.total + " " + cell.ratio + " " + cell.name);

        // 2. the same handle, calls with other types: wider numbers, boxes, classes above and below
        long asLong = (long) COUNT.get(cell);
        double asDouble = (double) COUNT.get(cell);
        Integer boxed = (Integer) COUNT.get(cell);
        Object asObject = COUNT.get(cell);
        Number asNumber = (Number) TOTAL.get(cell);
        say("an int read as", asLong + " " + asDouble + " " + boxed + " " + asObject + ", a long as a Number " + asNumber);
        TOTAL.set(cell, 7);
        RATIO.set(cell, 3);
        COUNT.set(cell, Integer.valueOf(9));
        COUNT.set(cell, (short) -3);
        TOTAL.set(cell, 'a');
        say("written from narrower types and boxes", cell.count + " " + cell.total + " " + cell.ratio);
        CharSequence text = (CharSequence) NAME.get(cell);
        Object named = NAME.get(cell);
        Comparable<?> held = (Comparable<?>) HELD.get(cell);
        NUMBER.set(cell, 2.5);
        Double number = (Double) NUMBER.get(cell);
        say("references read as", text + " " + named + " " + held + " " + number);
        say("a result that is not used", refused(() -> COUNT.getAndAdd(cell, 10)) + " " + cell.count);

        // 3. compare and set, and get and update, from places with their own types
        say("compare and set", COUNT.compareAndSet(cell, 7, 70) + " " + COUNT.compareAndSet(cell, 8, 80) + " "
                + TOTAL.compareAndSet(cell, 97, 1000) + " " + TOTAL.compareAndSet(cell, 97L, 1L) + " "
                + NAME.compareAndSet(cell, "renamed", "again") + " " + HELD.compareAndSet(cell, "held", 12));
        say("exchanged", (int) COUNT.compareAndExchange(cell, 70, 71) + " " + (long) TOTAL.getAndAdd(cell, 5) + " "
                + (String) NAME.getAndSet(cell, "last") + " " + (Object) HELD.getAndSet(cell, null) + " "
                + (long) COUNT.getAndBitwiseOr(cell, 0x100));
        say("fields now", cell.count + " " + cell.total + " " + cell.ratio + " " + cell.held + " " + cell.name + " "
                + cell.number);

        // 4. static fields and elements of arrays
        say("a static field", (int) SHARED.get() + " " + (long) SHARED.getAndAdd(5) + " " + shared + " "
                + (String) LABEL.getAndSet("relabelled") + " " + (CharSequence) LABEL.get() + " "
                + LABEL.compareAndSet("relabelled", null) + " " + label);
        int[] ints = {1, 2, 3};
        String[] texts = {"a", "b", "c"};
        INTS.set(ints, 1, 20);
        TEXTS.set(texts, 2, "z");
        say("elements", (int) INTS.get(ints, 1) + " " + (long) INTS.getAndAdd(ints, 0, 9) + " " + ints[0] + " "
                + (String) TEXTS.get(texts, 2) + " " + (Object) TEXTS.getAndSet(texts, 0, "first") + " " + texts[0] + " "
                + INTS.compareAndSet(ints, 2, 3, 30) + " " + ints[2]);

        // 5. what a place cannot pass, and what a handle with exact behavior refuses
        say("a String for an int", refused(() -> COUNT.set(cell, "five")));
        say("an int read as a String", refused(() -> { String wrong = (String) COUNT.get(cell); }));
        say("an Integer for a String", refused(() -> NAME.set(cell, (Object) 5)));
        say("no object", refused(() -> COUNT.set((Cell) null, 1)));
        say("too many arguments", refused(() -> COUNT.set(cell, 1, 2)));
        VarHandle exact = COUNT.withInvokeExactBehavior();
        say("exact, with its own types", refused(() -> exact.set(cell, 42)) + " " + (int) exact.get(cell));
        say("exact, with a long", refused(() -> exact.set(cell, 42L)));
        say("exact, read as a long", refused(() -> { long wide = (long) exact.get(cell); }));

        // 6. the same places many times, and the atomic classes that are made of handles
        long sum = 0;
        for (int round = 0; round < 300; round++) {
            COUNT.set(cell, round);
            sum += (long) COUNT.get(cell) + (int) COUNT.getAndAdd(cell, 1);
            TOTAL.getAndAdd(cell, round);
            if (NAME.compareAndSet(cell, "last", "next") || NAME.compareAndSet(cell, "next", "last")) {
                sum++;
            }
        }
        say("three hundred rounds", sum + " " + cell.count + " " + cell.total + " " + cell.name);
        AtomicReference<String> reference = new AtomicReference<>("start");
        AtomicBoolean flag = new AtomicBoolean();
        int changed = 0;
        for (int round = 0; round < 300; round++) {
            String before = reference.get();
            if (reference.compareAndSet(before, before.length() < 8 ? before + "." : "start")) {
                changed++;
            }
            if (flag.compareAndSet(round % 2 == 1, round % 2 == 0)) {
                changed++;
            }
        }
        say("an AtomicReference and an AtomicBoolean", changed + " " + reference.get() + " " + flag.get() + " "
                + reference.getAndSet("end") + " " + reference.updateAndGet(String::toUpperCase));
    }
}
