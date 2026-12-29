package samples.jit;

/**
 * Comparisons and branches, for the machine code that the just-in-time compiler makes of
 * them, and the poll that comes with a branch backward. A loop of machine code calls nothing
 * of the VM, so it asks at each of its rounds whether its thread has to stop: here a thread
 * is in such a loop for good, and the collector and a stack trace of that thread still get
 * their turn.
 */
public class BranchesAndThePollExample {
    private static volatile boolean inItsLoop;

    public static void main(String[] args) throws InterruptedException {
        System.out.println("two ints: " + ints(3, 3) + " " + ints(-3, 3) + " " + ints(3, -3) + " "
                + ints(Integer.MIN_VALUE, Integer.MAX_VALUE) + " " + ints(0, 0));
        Object one = new Object();
        Object other = new Object();
        System.out.println("two references: " + references(one, one) + " " + references(one, other) + " "
                + references(null, null) + " " + references(one, null));
        System.out.println("two longs: " + longs(1L << 40, 1L << 40) + " " + longs(1L << 40, 1L << 32) + " "
                + longs(Long.MIN_VALUE, Long.MAX_VALUE));
        System.out.println("two floats: " + floats(1.5f, 1.5f) + " " + floats(-0.0f, 0.0f) + " "
                + floats(1.5f, Float.NaN) + " " + floats(Float.NEGATIVE_INFINITY, 1.5f));
        System.out.println("two doubles: " + doubles(1.5, 1.5) + " " + doubles(Double.NaN, Double.NaN) + " "
                + doubles(2.5, 1.5));
        System.out.println("loops: " + whileLoop(100) + " " + doWhileLoop(100) + " " + forLoop(100) + " "
                + leftAndGoneOn(100));

        Thread spinner = new Thread(new Spinner(), "spinner");
        spinner.setDaemon(true);
        spinner.start();
        while (!inItsLoop) {
            Thread.sleep(1);
        }
        Thread.sleep(50);
        for (int i = 0; i < 5; i++) {
            System.gc();
        }
        System.out.println("collected five times with a thread in a loop that calls nothing");
        System.out.println("that thread is in: " + spinner.getStackTrace()[0].getMethodName());
        System.gc();
        System.out.println("and it is alive: " + spinner.isAlive());
    }

    static int ints(int a, int b) {
        int bits = 0;
        if (a == b) {
            bits = bits + 1;
        }
        if (a != b) {
            bits = bits + 2;
        }
        if (a < b) {
            bits = bits + 4;
        }
        if (a >= b) {
            bits = bits + 8;
        }
        if (a > b) {
            bits = bits + 16;
        }
        if (a <= b) {
            bits = bits + 32;
        }
        if (a == 0) {
            bits = bits + 64;
        }
        if (a != 0) {
            bits = bits + 128;
        }
        if (a < 0) {
            bits = bits + 256;
        }
        if (a >= 0) {
            bits = bits + 512;
        }
        if (a > 0) {
            bits = bits + 1024;
        }
        if (a <= 0) {
            bits = bits + 2048;
        }
        return bits;
    }

    static int references(Object a, Object b) {
        int bits = 0;
        if (a == b) {
            bits = bits + 1;
        }
        if (a != b) {
            bits = bits + 2;
        }
        return bits;
    }

    static int longs(long a, long b) {
        int bits = 0;
        if (a == b) {
            bits = bits + 1;
        }
        if (a < b) {
            bits = bits + 2;
        }
        if (a > b) {
            bits = bits + 4;
        }
        return bits;
    }

    static int floats(float a, float b) {
        int bits = 0;
        if (a == b) {
            bits = bits + 1;
        }
        if (a < b) {
            bits = bits + 2;
        }
        if (a > b) {
            bits = bits + 4;
        }
        if (a <= b) {
            bits = bits + 8;
        }
        if (a >= b) {
            bits = bits + 16;
        }
        if (a != b) {
            bits = bits + 32;
        }
        return bits;
    }

    static int doubles(double a, double b) {
        int bits = 0;
        if (a == b) {
            bits = bits + 1;
        }
        if (a < b) {
            bits = bits + 2;
        }
        if (a > b) {
            bits = bits + 4;
        }
        if (a <= b) {
            bits = bits + 8;
        }
        if (a >= b) {
            bits = bits + 16;
        }
        return bits;
    }

    static int whileLoop(int n) {
        int sum = 0;
        int i = 0;
        while (i < n) {
            sum = sum + i;
            i = i + 1;
        }
        return sum;
    }

    static int doWhileLoop(int n) {
        int sum = 0;
        int i = 0;
        do {
            sum = sum + i;
            i = i + 1;
        } while (i < n);
        return sum;
    }

    static long forLoop(int n) {
        long sum = 0;
        for (long i = 0; i < n; i = i + 1) {
            sum = sum + i;
        }
        return sum;
    }

    static int leftAndGoneOn(int n) {
        int sum = 0;
        int i = 0;
        while (true) {
            i = i + 1;
            if (i > n) {
                break;
            }
            if (i - i / 2 * 2 == 0) {
                continue;
            }
            sum = sum + i;
        }
        return sum;
    }

    static class Spinner implements Runnable {
        @Override
        public void run() {
            inItsLoop = true;
            forever();
        }
    }

    /** A loop with no call, no field and no exit: nothing in it gets to the VM by itself. */
    static long forever() {
        long i = 0;
        while (true) {
            i = i + 1;
        }
    }
}
