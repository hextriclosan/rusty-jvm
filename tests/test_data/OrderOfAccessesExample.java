package samples.concurrency.orderofaccesses;

import java.util.concurrent.CyclicBarrier;
import java.util.concurrent.atomic.AtomicLong;

/**
 * What one thread may see of what another wrote (JLS 17.4 and 17.5), looked for a great many times by
 * threads that run at once: each line counts how often something was seen that must not be.
 */
public class OrderOfAccessesExample {
    private static final int ROUNDS = 300_000;

    interface Work {
        void run() throws Exception;
    }

    // a volatile write, and then a read of what the other thread writes
    static volatile int x;
    static volatile int y;

    static class Fields {
        volatile int first;
        volatile int second;
        int plain;
        long wide;
        volatile int ready;
    }

    /** With final fields: whoever finds the object finds them written. */
    static class Made {
        final int number;
        final long wide;
        final int[] elements;
        final Made below;

        Made(int number, Made below) {
            this.number = number;
            this.wide = ~(long) number;
            this.elements = new int[]{number, number + 1};
            this.below = below;
        }

        boolean isWhole() {
            return wide == ~(long) number && elements.length == 2 && elements[0] == number && elements[1] == number + 1
                && (below == null || below.below == null && below.wide == ~(long) below.number);
        }
    }

    // handed over with no volatile and no lock
    static Made handedOver;
    static Object[] handedOverInAnArray = new Object[8];
    Made handedOverInAField;
    static Runnable lambda;

    static long wide;
    static double wideAndFloating;

    public static void main(String[] args) throws Exception {
        bothWriteAndRead();
        bothWriteAndReadFields();
        messageByAVolatile();
        objectsWithFinalFields();
        halvesOfALong();
        stopByAVolatile();
    }

    /** Runs the works at once, and waits for both to end. */
    private static void atOnce(Work... works) throws Exception {
        CyclicBarrier start = new CyclicBarrier(works.length);
        Thread[] threads = new Thread[works.length];
        for (int i = 0; i < works.length; i++) {
            Work work = works[i];
            threads[i] = new Thread(() -> {
                try {
                    start.await();
                    work.run();
                } catch (Exception e) {
                    throw new IllegalStateException(e);
                }
            });
            threads[i].start();
        }
        for (Thread thread : threads) {
            thread.join();
        }
    }

    /** One of the two comes second, and sees what the first one wrote. */
    private static void bothWriteAndRead() throws Exception {
        long neither = 0;
        for (int block = 0; block < 300; block++) {
            neither += pairs();
        }
        System.out.println("neither thread saw the other's volatile write: " + neither);
    }

    static volatile int turnOfX;
    static volatile int turnOfY;

    /** A thousand rounds, in which the two threads wait for each other by turning. */
    private static long pairs() throws Exception {
        int rounds = 1_000;
        int[] ofX = new int[rounds + 1];
        int[] ofY = new int[rounds + 1];
        x = 0;
        y = 0;
        turnOfX = 0;
        turnOfY = 0;
        atOnce(() -> {
            for (int i = 1; i <= rounds; i++) {
                x = i;
                ofY[i] = y;
                turnOfX = i;
                while (turnOfY < i) {
                    Thread.onSpinWait();
                }
            }
        }, () -> {
            for (int i = 1; i <= rounds; i++) {
                y = i;
                ofX[i] = x;
                turnOfY = i;
                while (turnOfX < i) {
                    Thread.onSpinWait();
                }
            }
        });
        long neither = 0;
        for (int i = 1; i <= rounds; i++) {
            neither += ofX[i] < i && ofY[i] < i ? 1 : 0;
        }
        return neither;
    }

    /** The same with fields of an object. */
    private static void bothWriteAndReadFields() throws Exception {
        long neither = 0;
        int rounds = 1_000;
        for (int block = 0; block < 300; block++) {
            Fields fields = new Fields();
            Fields turns = new Fields();
            int[] ofFirst = new int[rounds + 1];
            int[] ofSecond = new int[rounds + 1];
            atOnce(() -> {
                for (int i = 1; i <= rounds; i++) {
                    fields.first = i;
                    ofSecond[i] = fields.second;
                    turns.first = i;
                    while (turns.second < i) {
                        Thread.onSpinWait();
                    }
                }
            }, () -> {
                for (int i = 1; i <= rounds; i++) {
                    fields.second = i;
                    ofFirst[i] = fields.first;
                    turns.second = i;
                    while (turns.first < i) {
                        Thread.onSpinWait();
                    }
                }
            });
            for (int i = 1; i <= rounds; i++) {
                neither += ofFirst[i] < i && ofSecond[i] < i ? 1 : 0;
            }
        }
        System.out.println("nor its write of a volatile field: " + neither);
    }

    /** What was written before a volatile write is there for who read that. */
    private static void messageByAVolatile() throws Exception {
        Fields fields = new Fields();
        int[] elements = new int[4];
        AtomicLong stale = new AtomicLong();
        atOnce(() -> {
            for (int i = 1; i <= ROUNDS; i++) {
                fields.plain = i;
                fields.wide = -(long) i;
                elements[i & 3] = i;
                fields.ready = i;
            }
        }, () -> {
            int seen = 0;
            long wrong = 0;
            while (seen < ROUNDS) {
                seen = fields.ready;
                wrong += fields.plain < seen || fields.wide > -(long) seen || elements[seen & 3] < seen ? 1 : 0;
            }
            stale.addAndGet(wrong);
        });
        System.out.println("older than a volatile told: " + stale);
    }

    /** An object is whole for who finds it, however it was handed over. */
    private static void objectsWithFinalFields() throws Exception {
        OrderOfAccessesExample holder = new OrderOfAccessesExample();
        AtomicLong broken = new AtomicLong();
        Fields done = new Fields();
        Work reads = () -> {
            long wrong = 0;
            int found = 0;
            while (done.ready == 0) {
                Made one = handedOver;
                wrong += one != null && !one.isWhole() ? 1 : 0;
                Made two = (Made) handedOverInAnArray[found++ & 7];
                wrong += two != null && !two.isWhole() ? 1 : 0;
                Made three = holder.handedOverInAField;
                wrong += three != null && !three.isWhole() ? 1 : 0;
                Runnable four = lambda;
                if (four != null) {
                    four.run();
                }
            }
            broken.addAndGet(wrong);
        };
        AtomicLong ofLambdas = new AtomicLong();
        atOnce(() -> {
            Made below = new Made(-1, null);
            for (int i = 1; i <= ROUNDS; i++) {
                Made made = new Made(i, below);
                handedOver = made;
                handedOverInAnArray[i & 7] = new Made(i + 1, made.below);
                holder.handedOverInAField = new Made(i + 2, null);
                int number = i;
                long same = i;
                lambda = () -> {
                    if (number != same || number == 0) {
                        ofLambdas.incrementAndGet();
                    }
                };
            }
            done.ready = 1;
        }, reads, reads);
        System.out.println("objects that were not whole: " + broken + ", lambdas: " + ofLambdas);
    }

    /** No thread sees the upper half of one value with the lower half of another. */
    private static void halvesOfALong() throws Exception {
        AtomicLong torn = new AtomicLong();
        Fields done = new Fields();
        atOnce(() -> {
            for (int i = 1; i <= ROUNDS; i++) {
                wide = (long) i << 32 | i;
                wideAndFloating = Double.longBitsToDouble((long) i << 32 | i);
            }
            done.ready = 1;
        }, () -> {
            long wrong = 0;
            while (done.ready == 0) {
                long one = wide;
                long two = Double.doubleToRawLongBits(wideAndFloating);
                wrong += (int) (one >>> 32) != (int) one || (int) (two >>> 32) != (int) two ? 1 : 0;
            }
            torn.addAndGet(wrong);
        });
        System.out.println("torn in two: " + torn);
    }

    static volatile boolean stop;
    static int turns;

    /** A loop that reads a volatile field ends once another thread has written it. */
    private static void stopByAVolatile() throws Exception {
        int ended = 0;
        for (int i = 0; i < 20; i++) {
            stop = false;
            Thread thread = new Thread(() -> {
                int counted = 0;
                while (!stop) {
                    counted++;
                }
                turns = counted;
            });
            thread.start();
            Thread.sleep(5);
            stop = true;
            thread.join();
            ended += turns >= 0 ? 1 : 0;
        }
        System.out.println("loops that ended: " + ended);
    }
}
