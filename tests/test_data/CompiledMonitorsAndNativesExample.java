package samples.jit;

/**
 * Synchronized methods and native methods, for the code that the just-in-time compiler makes of
 * a method. A synchronized method takes its monitor when its frame starts and gives it back
 * when the frame ends, by a return or by an exception, whichever way the method runs. A native
 * method has no code to compile: compiled code calls it as the interpreter does.
 */
public class CompiledMonitorsAndNativesExample {
    private static final int ROUNDS = 2_000;
    private static int shared;
    private int own;

    public static void main(String[] args) throws InterruptedException {
        CompiledMonitorsAndNativesExample example = new CompiledMonitorsAndNativesExample();
        Thread first = new Thread(new Adder(example), "first");
        Thread second = new Thread(new Adder(example), "second");
        first.start();
        second.start();
        first.join();
        second.join();
        System.out.println("a synchronized method of the class: " + shared);
        System.out.println("a synchronized method of an object: " + example.own);
        System.out.println("a synchronized block: " + example.inABlock(ROUNDS));
        System.out.println("a synchronized method that throws: " + throwsAndGivesBack());
        System.out.println("a synchronized method that calls itself: " + countDown(50));
        System.out.println("a monitor that is waited for: " + handedOver());

        System.out.println("a native method: " + copied() + " " + Thread.currentThread().getName());
        System.out.println("natives of numbers: " + Long.toHexString(Double.doubleToRawLongBits(1.5)) + " "
                + Integer.toHexString(Float.floatToRawIntBits(-2.0f)) + " " + StrictMath.sqrt(2.0));
        System.out.println("natives of objects: " + sameHash(new Object()) + " " + "text".getClass().getName()
                + " " + new int[]{4, 5, 6}.clone()[2]);
        System.out.println("a native method in a loop: " + bitsOfDoubles(1_000));
        System.out.println("a clock that never goes back: " + clockGoesOn(1_000));
    }

    static synchronized void addShared(int n) {
        shared += n;
    }

    synchronized void addOwn(int n) {
        own += n;
    }

    static class Adder implements Runnable {
        private final CompiledMonitorsAndNativesExample example;

        Adder(CompiledMonitorsAndNativesExample example) {
            this.example = example;
        }

        @Override
        public void run() {
            for (int i = 0; i < ROUNDS; i++) {
                addShared(1);
                example.addOwn(2);
            }
        }
    }

    int inABlock(int rounds) {
        int count = 0;
        for (int i = 0; i < rounds; i++) {
            synchronized (this) {
                count += Thread.holdsLock(this) ? 1 : 0;
            }
        }
        return count + (Thread.holdsLock(this) ? 1 : 0);
    }

    static synchronized int refuses(int n) {
        if (n < 0) {
            throw new IllegalArgumentException("refused " + n);
        }
        return n;
    }

    static String throwsAndGivesBack() throws InterruptedException {
        String caught;
        try {
            caught = "passed " + refuses(-1);
        } catch (IllegalArgumentException e) {
            caught = e.getMessage();
        }
        boolean held = Thread.holdsLock(CompiledMonitorsAndNativesExample.class);
        // another thread gets the monitor that the exception gave back
        int[] taken = new int[1];
        Thread other = new Thread(new Runnable() {
            @Override
            public void run() {
                taken[0] = refuses(9);
            }
        });
        other.start();
        other.join();
        return caught + ", held " + held + ", then taken for " + taken[0];
    }

    static synchronized int countDown(int n) {
        return n == 0 ? 0 : 1 + countDown(n - 1);
    }

    static String handedOver() throws InterruptedException {
        Object lock = new Object();
        String[] box = new String[1];
        Thread giver = new Thread(new Runnable() {
            @Override
            public void run() {
                synchronized (lock) {
                    box[0] = "given";
                    lock.notifyAll();
                }
            }
        });
        synchronized (lock) {
            giver.start();
            while (box[0] == null) {
                lock.wait();
            }
        }
        giver.join();
        return box[0];
    }

    static String copied() {
        char[] from = {'n', 'a', 't', 'i', 'v', 'e'};
        char[] to = new char[4];
        System.arraycopy(from, 2, to, 0, 4);
        return new String(to);
    }

    static boolean sameHash(Object object) {
        return System.identityHashCode(object) == object.hashCode();
    }

    static long bitsOfDoubles(int n) {
        long bits = 0;
        for (int i = 0; i < n; i++) {
            bits ^= Double.doubleToRawLongBits(i * 0.5);
        }
        return bits;
    }

    static boolean clockGoesOn(int n) {
        long before = System.nanoTime();
        for (int i = 0; i < n; i++) {
            long now = System.nanoTime();
            if (now < before) {
                return false;
            }
            before = now;
        }
        return true;
    }
}
