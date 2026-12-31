package samples.jit;

import java.util.concurrent.atomic.AtomicInteger;

/**
 * Objects made in loops that get hot, before a class with a finalizer is loaded and after: those of
 * that class are finalized, each once, and those of the other classes are not touched by it.
 */
@SuppressWarnings({"deprecation", "removal"})
public class FinalizersInHotLoopsExample {
    static final AtomicInteger FINALIZED = new AtomicInteger();

    static class Plain {
        int number;

        Plain(int number) {
            this.number = number;
        }
    }

    static class Noted extends Plain {
        Noted(int number) {
            super(number);
        }

        @Override
        protected void finalize() {
            FINALIZED.addAndGet(number);
        }
    }

    /** Inherits the finalizer. */
    static class Below extends Noted {
        Below() {
            super(1000);
        }
    }

    /** Takes the finalizer back, with one that does nothing. */
    static class Quiet extends Noted {
        Quiet(int number) {
            super(number);
        }

        @Override
        protected void finalize() {
        }
    }

    public static void main(String[] args) throws InterruptedException {
        System.out.println("plain: " + plain(20_000));
        System.out.println("mixed: " + mixed(6_000));
        // 2,000 objects that note one, 2,000 that note a thousand, and 2,000 that note nothing
        int expected = 2_000 + 2_000 * 1_000;
        long deadline = System.nanoTime() + 60_000_000_000L;
        while (FINALIZED.get() < expected && System.nanoTime() < deadline) {
            System.gc();
            Thread.sleep(5);
        }
        System.out.println("plain: " + plain(20_000));
        System.gc();
        Thread.sleep(20);
        System.out.println("finalized: " + FINALIZED.get());
    }

    private static long plain(int rounds) {
        long sum = 0;
        for (int i = 0; i < rounds; i++) {
            sum += new Plain(i).number;
        }
        return sum;
    }

    private static long mixed(int rounds) {
        long sum = 0;
        for (int i = 0; i < rounds; i++) {
            Plain made = switch (i % 3) {
                case 0 -> new Noted(1);
                case 1 -> new Below();
                default -> new Quiet(5);
            };
            sum += made.number + new Plain(2).number;
        }
        return sum;
    }
}
