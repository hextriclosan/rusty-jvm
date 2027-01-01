package samples.jit;

/**
 * Recursion of compiled code that gets near the end of the stack, goes past it, and has no loop where
 * a thread could stop for a collection.
 */
public class RecursionInCompiledCodeExample {
    private static int depth;
    private static volatile boolean done;

    public static void main(String[] args) throws InterruptedException {
        // hot before it gets deep
        long warm = 0;
        for (int i = 0; i < 3_000; i++) {
            warm += sum(10) + wide(5, 1, 2, 3, 4) + fibonacci(5);
        }
        System.out.println("warm: " + warm);

        for (int round = 0; round < 3; round++) {
            depth = 0;
            try {
                endless(1, 2);
                System.out.println("no end?");
            } catch (StackOverflowError e) {
                System.out.println("past the end: " + (depth > 1000) + ", after it: " + sum(1000));
            }
        }

        // as deep as a stack of this size allows, most of it used
        Thread deep = new Thread(null, () -> System.out.println("deep: " + sum(40_000)
                + " " + wide(20_000, 1, 2, 3, 4)), "deep", 8L * 1024 * 1024);
        deep.start();
        deep.join();
        Thread small = new Thread(null, () -> {
            depth = 0;
            try {
                endless(1, 2);
            } catch (StackOverflowError e) {
                System.out.println("small: " + (depth > 100) + " " + sum(100));
            }
        }, "small", 200L * 1024);
        small.start();
        small.join();

        // one thread only calls, and others collect meanwhile
        long[] result = new long[1];
        Thread calls = new Thread(() -> result[0] = fibonacci(27));
        Thread collects = new Thread(() -> {
            while (!done) {
                System.gc();
            }
        });
        collects.start();
        calls.start();
        calls.join();
        done = true;
        collects.join();
        System.out.println("while others collect: " + result[0]);

        long trees = 0;
        for (int i = 0; i < 30; i++) {
            trees += size(tree(12));
        }
        System.out.println("trees: " + trees);
    }

    private static long sum(int n) {
        return n == 0 ? 0 : n + sum(n - 1);
    }

    private static long wide(int n, long a, long b, double c, long d) {
        if (n == 0) {
            return a + b + (long) c + d;
        }
        long x = a + 1;
        long y = b ^ x;
        double z = c + 1;
        return x + y + wide(n - 1, y & 0xffff, x & 0xffff, z, d);
    }

    private static int fibonacci(int n) {
        return n < 2 ? n : fibonacci(n - 1) + fibonacci(n - 2);
    }

    private static int endless(int a, int b) {
        depth++;
        return endless(b, a) + 1;
    }

    private static Object[] tree(int depth) {
        return depth == 0 ? new Object[0] : new Object[] {tree(depth - 1), tree(depth - 1)};
    }

    private static int size(Object[] tree) {
        return tree.length == 0 ? 1 : 1 + size((Object[]) tree[0]) + size((Object[]) tree[1]);
    }
}
