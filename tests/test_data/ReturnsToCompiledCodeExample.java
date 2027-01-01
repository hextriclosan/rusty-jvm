package samples.jit;

/**
 * Calls of compiled code whose frames are looked at after they returned, or while they are there: what
 * each kind of method returns, where an exception comes from when calls returned before it, and the
 * monitors that a method gets.
 */
public class ReturnsToCompiledCodeExample {
    private static final int ROUNDS = 20_000;
    private static final Object LOCK = new Object();
    private static int count;

    private int field = 3;

    public static void main(String[] args) {
        System.out.println("values: " + values());
        System.out.println("references: " + references());
        System.out.println("thrown after a call: " + thrownAfterACall());
        System.out.println("caught between calls: " + caughtBetweenCalls());
        System.out.println("monitors: " + monitors());
        System.out.println("made while calls are there: " + madeInCalls());
        trace();
    }

    // each is too large, or has a loop, so that it is a call and not a part of its caller
    private static void nothing(int a) {
        for (int i = 0; i < 2; i++) {
            count += a;
        }
    }

    private static int anInt(int a, long b, int c) {
        int sum = c;
        for (int i = 0; i < 2; i++) {
            sum += a + (int) b;
        }
        return sum;
    }

    private static long aLong(long a) {
        long product = a;
        for (int i = 0; i < 2; i++) {
            product = product * 31 + i;
        }
        return product;
    }

    private static double aDouble(int a, double b) {
        double sum = a;
        for (int i = 0; i < 2; i++) {
            sum += b / 3;
        }
        return sum;
    }

    private static long noArguments() {
        long sum = 1L << 40;
        for (int i = 0; i < 2; i++) {
            sum += count;
        }
        return sum;
    }

    private static boolean aBoolean(int a) {
        boolean is = false;
        for (int i = 0; i < 2; i++) {
            is ^= (a >> i & 1) == 1;
        }
        return is;
    }

    private static String values() {
        long sum = 0;
        double sumOfDoubles = 0;
        int trues = 0;
        for (int i = 0; i < ROUNDS; i++) {
            nothing(i);
            // values below the arguments of a call stay where they are
            sum = sum * 7 + anInt(i, aLong(i), anInt(1, 2L, i)) + aLong(sum) - noArguments();
            sumOfDoubles += aDouble(i, aDouble(1, i)) - i;
            trues += aBoolean(i) ? 1 : 0;
        }
        return sum + " " + sumOfDoubles + " " + trues + " " + count;
    }

    private static Object same(Object object, int times) {
        Object same = null;
        for (int i = 0; i < times; i++) {
            same = object;
        }
        return same;
    }

    private static String references() {
        int length = 0;
        int nulls = 0;
        for (int i = 0; i < ROUNDS; i++) {
            String text = (String) same("text" + i, 1);
            length += text.length();
            nulls += same(text, 0) == null ? 1 : 0;
        }
        return length + " " + nulls;
    }

    private static int divided(int a, int b) {
        int sum = 0;
        for (int i = 0; i < 2; i++) {
            sum += a / b;
        }
        return sum;
    }

    private static int fieldOf(ReturnsToCompiledCodeExample object, int i) {
        // the exception is of the line below, and not of that of the call
        int sum = anInt(i, 1L, 1);
        return sum + object.field;
    }

    private static String thrownAfterACall() {
        int thrown = 0;
        int lines = 0;
        int first = 0;
        ReturnsToCompiledCodeExample object = new ReturnsToCompiledCodeExample();
        // only the last one throws: a VM can leave the trace out of an exception that is thrown often
        for (int i = 0; i < ROUNDS; i++) {
            try {
                thrown += fieldOf(i == ROUNDS - 1 ? null : object, i) & 1;
            } catch (NullPointerException e) {
                StackTraceElement[] trace = e.getStackTrace();
                first = first == 0 ? trace[1].getLineNumber() : first;
                lines += trace[0].getLineNumber() * 1000 + trace[1].getLineNumber() - first;
                thrown += trace.length;
            }
        }
        return thrown + " " + lines;
    }

    private static String caughtBetweenCalls() {
        int inFirst = 0;
        int inSecond = 0;
        int sum = 0;
        for (int i = 0; i < ROUNDS; i++) {
            try {
                sum += divided(100, i % 500);
            } catch (ArithmeticException e) {
                inFirst++;
            }
            sum += anInt(i, 2L, 3);
            try {
                // the call before the division has returned
                sum += anInt(i, 1L, 1) / (i % 250);
            } catch (ArithmeticException e) {
                inSecond++;
            }
        }
        return inFirst + " " + inSecond + " " + sum;
    }

    private static synchronized int inAMonitor(int a) {
        return anInt(a, 1L, Thread.holdsLock(ReturnsToCompiledCodeExample.class) ? 1 : 0);
    }

    private static int withAMonitor(int a) {
        int sum;
        synchronized (LOCK) {
            sum = anInt(a, 2L, Thread.holdsLock(LOCK) ? 1 : 0);
            if (a % 100 == 99) {
                return sum + 1;
            }
        }
        return sum + (Thread.holdsLock(LOCK) ? 1000 : 0);
    }

    private static String monitors() {
        long sum = 0;
        for (int i = 0; i < ROUNDS; i++) {
            sum += inAMonitor(i) + withAMonitor(i);
        }
        return sum + " " + Thread.holdsLock(LOCK)
                + " " + Thread.holdsLock(ReturnsToCompiledCodeExample.class);
    }

    private record Node(Node left, Node right, int value) {
    }

    private static Node tree(int depth, int value) {
        if (depth == 0) {
            return new Node(null, null, value);
        }
        // the first tree is on the operand stack while the second is made
        return new Node(tree(depth - 1, 2 * value), tree(depth - 1, 2 * value + 1), value);
    }

    private static long sumOf(Node node) {
        return node == null ? 0 : node.value() + sumOf(node.left()) + sumOf(node.right());
    }

    private static long madeInCalls() {
        long sum = 0;
        for (int i = 0; i < 40; i++) {
            sum += sumOf(tree(9, 1));
        }
        return sum;
    }

    private static int down(int depth, int[] numbers, int last) {
        if (depth == 0) {
            return numbers[last];
        }
        int before = anInt(depth, 1L, 1);
        return before + down(depth - 1, numbers, last);
    }

    private static void trace() {
        int[] numbers = new int[3];
        int sum = 0;
        for (int i = 0; i < 3_000; i++) {
            sum += down(3, numbers, i % 3);
        }
        System.out.println("down: " + sum);
        StackTraceElement[] last = {};
        try {
            down(3, numbers, 3);
        } catch (ArrayIndexOutOfBoundsException e) {
            last = e.getStackTrace();
        }
        for (StackTraceElement element : last) {
            System.out.println("at " + element);
        }
    }
}
