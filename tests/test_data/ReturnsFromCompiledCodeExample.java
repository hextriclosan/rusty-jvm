package samples.jit;

/**
 * Returns, for the code of the just-in-time compiler, which has the handler of the returns
 * pop its frame: a value of every type, to code that called and to the interpreter, from a
 * loop, from a {@code try} with a {@code finally}, out of a {@code synchronized} method, which
 * gives its monitor up, and out of a constructor. Each method is called many times, so that
 * it has code after its first calls.
 */
public class ReturnsFromCompiledCodeExample {
    static class Counter {
        private int count;
        private final String name;

        Counter(String name) {
            this.name = name;
            if (name.isEmpty()) {
                return;
            }
            count = name.length();
        }

        synchronized int next() {
            return ++count;
        }

        static synchronized long twice(long number) {
            return number * 2;
        }

        Counter self() {
            return this;
        }

        String name() {
            return name;
        }
    }

    static int finallyRan;

    public static void main(String[] args) {
        long sum = 0;
        double wide = 0;
        StringBuilder text = new StringBuilder();
        Counter counter = new Counter("counter");
        for (int round = 1; round <= 12; round++) {
            sum += ofBoolean(round) ? 1 : 0;
            sum += ofByte(round) + ofShort(round) + ofChar(round) + ofInt(round);
            sum += ofLong(round);
            wide += ofFloat(round) + ofDouble(round);
            text.append(ofString(round)).append(ofArray(round).length);
            nothing(round);
            sum += firstAbove(round, 5);
            sum += withFinally(round);
            sum += counter.next() + Counter.twice(round);
            sum += counter.self().name().length() + new Counter("").name().length();
        }
        System.out.println("the sum: " + sum);
        System.out.println("of float and double: " + wide);
        System.out.println("the text: " + text);
        System.out.println("finally ran " + finallyRan + " times, and the counter is at " + counter.next());

        // the monitor of a synchronized method is free after each return
        Thread other = new Thread(() -> {
            for (int i = 0; i < 100; i++) {
                counter.next();
                Counter.twice(i);
            }
        });
        other.start();
        for (int i = 0; i < 100; i++) {
            counter.next();
            Counter.twice(i);
        }
        try {
            other.join();
        } catch (InterruptedException e) {
            throw new IllegalStateException(e);
        }
        System.out.println("after two threads the counter is at " + counter.next());
    }

    static boolean ofBoolean(int n) {
        return n % 2 == 0;
    }

    static byte ofByte(int n) {
        return (byte) (n * 100);
    }

    static short ofShort(int n) {
        return (short) (n * 30_000);
    }

    static char ofChar(int n) {
        return (char) ('a' + n);
    }

    static int ofInt(int n) {
        return Integer.MAX_VALUE - n;
    }

    static long ofLong(int n) {
        return 5_000_000_000L * n;
    }

    static float ofFloat(int n) {
        return n / 4f;
    }

    static double ofDouble(int n) {
        return n / 3.0;
    }

    static String ofString(int n) {
        return n % 3 == 0 ? null : "s" + n;
    }

    static int[] ofArray(int n) {
        return new int[n % 4];
    }

    static void nothing(int n) {
        if (n > 100) {
            throw new IllegalArgumentException();
        }
    }

    // a return out of the middle of a loop
    static int firstAbove(int start, int limit) {
        for (int i = start; ; i += 3) {
            if (i > limit) {
                return i;
            }
        }
    }

    static int withFinally(int n) {
        try {
            if (n % 2 == 0) {
                return n * 10;
            }
            return n;
        } finally {
            finallyRan++;
        }
    }
}
