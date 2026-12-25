package samples.concurrency.arrayelements;

import java.lang.invoke.MethodHandles;
import java.lang.invoke.VarHandle;
import java.nio.ByteBuffer;
import java.nio.ByteOrder;
import java.util.Arrays;

/**
 * The elements of arrays, read and written by several threads at once with nothing between them:
 * a thread that writes an element leaves its neighbours as they are, whatever their size (JLS
 * §17.6), a value of two threads is always one of theirs, and an element compared and swapped
 * loses no count. Then the bytes of an array seen as values of another size, through a view and
 * through a buffer, where a whole one lies and where none does.
 */
public class ArrayElementsExample {
    static final int THREADS = 4;
    static final int ROUNDS = 2_000;

    abstract static class Worker extends Thread {
        final int index;

        Worker(int index) {
            this.index = index;
        }

        abstract void work();

        @Override
        public void run() {
            work();
        }
    }

    interface Workers {
        Worker of(int index);
    }

    static void inThreads(Workers workers) throws InterruptedException {
        Worker[] threads = new Worker[THREADS];
        for (int i = 0; i < THREADS; i++) {
            threads[i] = workers.of(i);
            threads[i].start();
        }
        for (Worker thread : threads) {
            thread.join();
        }
    }

    /** Each thread counts in an element of its own, next to those of the others. */
    static void neighbours() throws InterruptedException {
        final byte[] bytes = new byte[THREADS];
        final short[] shorts = new short[THREADS];
        final char[] chars = new char[THREADS];
        final int[] ints = new int[THREADS];
        final long[] longs = new long[THREADS];
        final float[] floats = new float[THREADS];
        final double[] doubles = new double[THREADS];
        final boolean[] booleans = new boolean[THREADS];
        inThreads(new Workers() {
            public Worker of(int index) {
                return new Worker(index) {
                    void work() {
                        for (int round = 0; round < ROUNDS; round++) {
                            bytes[index]++;
                            shorts[index]++;
                            chars[index]++;
                            ints[index]++;
                            longs[index] += 0x1_0000_0001L;
                            floats[index] += 0.5f;
                            doubles[index] += 0.25;
                            booleans[index] = !booleans[index];
                        }
                    }
                };
            }
        });
        boolean counted = true;
        for (int i = 0; i < THREADS; i++) {
            counted &= bytes[i] == (byte) ROUNDS && shorts[i] == (short) ROUNDS && chars[i] == (char) ROUNDS
                    && ints[i] == ROUNDS && longs[i] == ROUNDS * 0x1_0000_0001L && floats[i] == ROUNDS * 0.5f
                    && doubles[i] == ROUNDS * 0.25 && booleans[i] == (ROUNDS % 2 == 1);
        }
        System.out.println("each thread counted in an element of its own, of every type: " + counted);
    }

    /** Two threads write one element, each a value of its own, and the others read it. */
    static void oneOfTheirs() throws InterruptedException {
        final long[] longs = new long[1];
        final double[] doubles = new double[1];
        final Object[] objects = new Object[1];
        final long[] theirLongs = {0x1111_1111_1111_1111L, 0x2222_2222_2222_2222L};
        final double[] theirDoubles = {Double.MIN_VALUE, -Double.MAX_VALUE};
        final Object[] theirObjects = {"of the first", Integer.valueOf(2)};
        final boolean[] whole = new boolean[THREADS];
        inThreads(new Workers() {
            public Worker of(int index) {
                return new Worker(index) {
                    void work() {
                        boolean wholeHere = true;
                        for (int round = 0; round < ROUNDS; round++) {
                            if (index < 2) {
                                longs[0] = theirLongs[index];
                                doubles[0] = theirDoubles[index];
                                objects[0] = theirObjects[index];
                            }
                            long l = longs[0];
                            double d = doubles[0];
                            Object o = objects[0];
                            wholeHere &= l == 0 || l == theirLongs[0] || l == theirLongs[1];
                            wholeHere &= d == 0 || d == theirDoubles[0] || d == theirDoubles[1];
                            wholeHere &= o == null || o == theirObjects[0] || o == theirObjects[1];
                        }
                        whole[index] = wholeHere;
                    }
                };
            }
        });
        System.out.println("an element two threads write is always what one of them wrote: "
                + (whole[0] && whole[1] && whole[2] && whole[3]));
    }

    static final VarHandle INTS = MethodHandles.arrayElementVarHandle(int[].class);
    static final VarHandle LONGS = MethodHandles.arrayElementVarHandle(long[].class);
    static final VarHandle BYTES = MethodHandles.arrayElementVarHandle(byte[].class);
    static final VarHandle OBJECTS = MethodHandles.arrayElementVarHandle(Object[].class);

    static class Link {
        final Link next;

        Link(Link next) {
            this.next = next;
        }
    }

    /** All threads count in one element, comparing and swapping it. */
    static void comparedAndSwapped() throws InterruptedException {
        final int[] ints = new int[3];
        final long[] longs = new long[3];
        final byte[] bytes = new byte[5];
        final Object[] links = new Object[3];
        inThreads(new Workers() {
            public Worker of(int index) {
                return new Worker(index) {
                    void work() {
                        for (int round = 0; round < ROUNDS; round++) {
                            int held;
                            do {
                                held = (int) INTS.getVolatile(ints, 1);
                            } while (!INTS.compareAndSet(ints, 1, held, held + 1));
                            LONGS.getAndAdd(longs, 1, 0x1_0000_0001L);
                            BYTES.getAndAdd(bytes, 4, (byte) 1);
                            Link top;
                            do {
                                top = (Link) OBJECTS.getVolatile(links, 1);
                            } while (!OBJECTS.compareAndSet(links, 1, top, new Link(top)));
                        }
                    }
                };
            }
        });
        int linked = 0;
        for (Link link = (Link) links[1]; link != null; link = link.next) {
            linked++;
        }
        System.out.println("counted by all threads in one element: " + ints[1] + ", " + Long.toHexString(longs[1])
                + ", " + bytes[4] + ", " + linked + " links, and next to it: " + ints[0] + ints[2] + longs[0] + longs[2]
                + bytes[3] + links[0] + links[2]);
    }

    /** The bytes of an array as values of another size. */
    static void views() {
        VarHandle longsOf = MethodHandles.byteArrayViewVarHandle(long[].class, ByteOrder.BIG_ENDIAN);
        VarHandle intsOf = MethodHandles.byteArrayViewVarHandle(int[].class, ByteOrder.LITTLE_ENDIAN);
        VarHandle charsOf = MethodHandles.byteArrayViewVarHandle(char[].class, ByteOrder.BIG_ENDIAN);
        byte[] bytes = new byte[24];
        longsOf.set(bytes, 0, 0x0102_0304_0506_0708L);
        longsOf.set(bytes, 11, 0x1112_1314_1516_1718L);
        intsOf.set(bytes, 20, 0xCAFE_BABE);
        System.out.println("a long where a whole one lies, a long where none does, an int: " + Arrays.toString(bytes));
        System.out.println("read back: " + Long.toHexString((long) longsOf.get(bytes, 0)) + " "
                + Long.toHexString((long) longsOf.get(bytes, 11)) + " " + Integer.toHexString((int) intsOf.get(bytes, 20))
                + " " + Integer.toHexString((int) intsOf.get(bytes, 1)) + " "
                + Integer.toHexString((char) charsOf.get(bytes, 13)));

        ByteBuffer big = ByteBuffer.wrap(bytes);
        ByteBuffer little = ByteBuffer.wrap(bytes).order(ByteOrder.LITTLE_ENDIAN);
        big.putShort(9, (short) 0x7F80).putDouble(1, -2.5);
        little.putInt(19, 0x3FC0_0000);
        System.out.println("through a buffer: " + Arrays.toString(bytes) + " " + big.getDouble(1) + " "
                + Integer.toHexString(little.getInt(19)) + " " + Long.toHexString(big.getLong(16)) + " "
                + Long.toHexString(little.getLong(16)));

        short[] shorts = {1, 2, 3, 4, 5, 6};
        short[] copy = shorts.clone();
        System.arraycopy(shorts, 0, shorts, 2, 4);
        Arrays.fill(copy, 1, 3, (short) -1);
        System.out.println("moved within itself: " + Arrays.toString(shorts) + ", and a copy filled: "
                + Arrays.toString(copy));
    }

    public static void main(String[] args) throws InterruptedException {
        neighbours();
        oneOfTheirs();
        comparedAndSwapped();
        views();
    }
}
