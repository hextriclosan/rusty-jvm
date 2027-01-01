package samples.jit;

import java.util.ArrayList;
import java.util.List;

/**
 * Small methods that write, and then do what needs a frame: a check that fails, a new object, a call
 * of a method with a loop, a store of a reference to an array, a call on an object of a class that
 * came late. They are called in loops that get hot, and then with what fails. What they wrote is
 * written once, and each frame is there for whoever looks: an exception, the collector, a method
 * that asks for the stack.
 */
public class FramesMadeInsideExample {
    static int written;
    static Object kept;

    static class Node {
        final int number;
        final long wide;
        final Node next;
        final int[] numbers;

        Node(int number, long wide, Node next) {
            written++;
            this.number = number;
            this.wide = wide;
            this.next = next;
            this.numbers = new int[] {number, number + 1};
        }

        long sum() {
            return number + wide + numbers[1] + (next == null ? 0 : next.number);
        }
    }

    interface Step {
        int by(int n);
    }

    record Plus(int of) implements Step {
        @Override
        public int by(int n) {
            written++;
            return n + of;
        }
    }

    record Times(int of) implements Step {
        @Override
        public int by(int n) {
            return n * of;
        }
    }

    record Minus(int of) implements Step {
        @Override
        public int by(int n) {
            written += 2;
            return n - of;
        }
    }

    public static void main(String[] args) {
        for (int round = 0; round < 3; round++) {
            System.out.println(nodes(3000) + " " + loops(3000) + " " + steps(3000, new Plus(3), new Times(2))
                    + " " + stores(3000) + " " + caught(3000));
        }
        System.out.println(nodes(60_000));
        System.out.println(steps(3000, new Minus(1), new Plus(4)));
        for (int what = 0; what < 9; what++) {
            thrown(what);
        }
        System.out.println(stack(200));
        System.out.println("deep: " + (overflows() > 500));
        System.out.println("written: " + written);
    }

    /** Makes an object from two that are nowhere but in the method while the next is made. */
    private static Node pair(int number, long wide) {
        Node first = new Node(number, wide, null);
        Node second = new Node(number + 1, -wide, first);
        return new Node(number + 2, wide * 2, second);
    }

    private static Node pairOfThree(int number, double part) {
        String name;
        written++;
        Node made = pair(number, (long) (part * 10));
        if (number % 2 == 0) {
            name = "even";
        } else {
            name = "odd!";
        }
        kept = name;
        return new Node(name.length(), made.sum(), made.next);
    }

    private static long nodes(int count) {
        long sum = 0;
        for (int i = 0; i < count; i++) {
            Node node = pairOfThree(i, i / 4.0);
            sum = sum * 31 + node.sum() + node.next.next.sum() + node.next.numbers[0];
        }
        return sum;
    }

    /** Has a loop: it is called. */
    private static int sumTo(int n) {
        int sum = 0;
        for (int i = 1; i <= n; i++) {
            sum += i;
        }
        return sum;
    }

    private static long wideSumTo(int n, long and, double more) {
        long sum = and;
        for (int i = 1; i <= n; i++) {
            sum += i;
        }
        return sum + (long) more;
    }

    private static int writesAndSums(int n, int below) {
        written++;
        return below - sumTo(n % 7) * 2;
    }

    private static long writesAndSumsWide(long first, int n, Object name, double last) {
        written++;
        long sum = first * 3 + wideSumTo(n % 5, first, last);
        kept = name;
        return sum - (long) last;
    }

    private static long loops(int count) {
        long sum = 0;
        for (int i = 0; i < count; i++) {
            sum = sum * 7 + i + writesAndSums(i, i * 2) + writesAndSumsWide(i * 5L, i, "name", i / 2.0);
        }
        return sum;
    }

    private static int twoSteps(Step first, Step second, int n) {
        int before = written;
        written = before + 1;
        return second.by(first.by(n)) + before % 2;
    }

    private static long steps(int count, Step first, Step second) {
        long sum = 0;
        for (int i = 0; i < count; i++) {
            sum = sum * 3 + twoSteps(first, second, i) + twoSteps(second, first, i);
        }
        return sum;
    }

    private static Object put(Object[] into, int at, Object value) {
        written++;
        Object before = into[at];
        into[at] = value;
        return before;
    }

    private static int stores(int count) {
        Object[] into = new Object[5];
        int nulls = 0;
        for (int i = 0; i < count; i++) {
            if (put(into, i % 5, i % 3 == 0 ? null : "text") == null) {
                nulls++;
            }
        }
        return nulls;
    }

    private static int checked(int n) {
        if (n % 100 == 99) {
            throw new IllegalStateException("at " + n);
        }
        return sumTo(n % 3);
    }

    /** Has a handler: the exception is caught in the frame that was made for the call. */
    private static int checkedOrLess(int n) {
        written++;
        int more = n + 1;
        try {
            return checked(n) + more;
        } catch (IllegalStateException e) {
            return -more - e.getMessage().length();
        }
    }

    private static long caught(int count) {
        long sum = 0;
        for (int i = 0; i < count; i++) {
            sum = sum * 5 + checkedOrLess(i);
        }
        return sum;
    }

    private static int divides(int n, int by) {
        written++;
        return n / by;
    }

    private static int dividesToo(int n, int by) {
        kept = null;
        return 1 + divides(n + 1, by);
    }

    private static int numberOf(Node node, int more) {
        written += more;
        return node.number;
    }

    private static int numberOfNext(Node node) {
        written++;
        return numberOf(node.next, 1) + 1;
    }

    private static String cast(Object value) {
        written++;
        return (String) value;
    }

    private static int[] array(int length) {
        written++;
        return new int[length];
    }

    private static void thrown(int what) {
        Node node = new Node(1, 2, new Node(3, 4, null));
        int before = written;
        for (int i = 0; i < 300; i++) {
            one(what, i, i == 299, node, before);
        }
    }

    private static void one(int what, int i, boolean fails, Node node, int before) {
        try {
            switch (what) {
                case 0 -> dividesToo(i, fails ? 0 : 3);
                case 1 -> numberOfNext(fails ? node.next : node);
                case 2 -> cast(fails ? (Object) node : "text");
                case 3 -> array(fails ? -1 : 3);
                case 4 -> put(fails ? new Integer[2] : new Object[2], 1, "text");
                case 5 -> put(new Object[2], fails ? 2 : 0, "text");
                case 6 -> twoSteps(new Plus(1), fails ? null : new Plus(2), i);
                case 7 -> checkedInside(fails ? 99 : 1);
                default -> writesAndThrows(fails ? -1 : 1);
            }
        } catch (RuntimeException e) {
            StringBuilder text = new StringBuilder(e.getClass().getSimpleName());
            for (StackTraceElement at : e.getStackTrace()) {
                text.append(" | ").append(at.getMethodName()).append(':').append(at.getLineNumber());
            }
            System.out.println(text + " | written " + (written - before));
        }
    }

    private static int checkedInside(int n) {
        written++;
        return checked(n) + 1;
    }

    private static int writesAndThrows(int n) {
        written++;
        if (n < 0) {
            throw new IllegalArgumentException("below zero");
        }
        return n;
    }

    /** Asks for the stack from a method that is called inside two others. */
    private static String names() {
        List<String> names = new ArrayList<>();
        StackWalker.getInstance().forEach(frame -> names.add(frame.getMethodName() + ":" + frame.getLineNumber()));
        return String.join(" ", names);
    }

    private static String namesInside(int n) {
        written++;
        return n + names();
    }

    private static String namesInsideTwo(int n) {
        written++;
        return namesInside(n + 1);
    }

    private static String stack(int count) {
        String names = "";
        for (int i = 0; i < count; i++) {
            names = namesInsideTwo(i);
        }
        return names;
    }

    private static int depth;

    private static int deeper(int n) {
        depth++;
        return deepest(n + 1) + 1;
    }

    private static int deepest(int n) {
        depth++;
        return deeper(n + 1) + 1;
    }

    private static int overflows() {
        try {
            return deeper(0);
        } catch (StackOverflowError e) {
            return depth;
        }
    }
}
