package samples.concurrency.atomicaccess;

import java.lang.invoke.MethodHandles;
import java.lang.invoke.VarHandle;
import java.nio.ByteBuffer;
import java.nio.ByteOrder;
import java.util.Arrays;
import java.util.concurrent.ConcurrentHashMap;
import java.util.concurrent.atomic.AtomicInteger;
import java.util.concurrent.atomic.AtomicIntegerArray;
import java.util.concurrent.atomic.AtomicIntegerFieldUpdater;
import java.util.concurrent.atomic.AtomicLong;
import java.util.concurrent.atomic.AtomicLongArray;
import java.util.concurrent.atomic.AtomicLongFieldUpdater;
import java.util.concurrent.atomic.AtomicReferenceArray;
import java.util.concurrent.atomic.AtomicReferenceFieldUpdater;

/**
 * Reads, writes and compare-and-set that the JDK does by an object and an offset in it
 * (jdk.internal.misc.Unsafe): on the fields of an object, of its own class and of a
 * superclass, on the static fields of a class, on the elements of an array, and on the bytes
 * of an array of bytes that a buffer is a view of. Each is of the value it was asked for and
 * of no neighbour, and a compare-and-set is one step for threads that do it at once.
 */
public class AtomicAccessExample {

    static class Base {
        volatile int count = 1;
        volatile long total = 2;
        volatile Object held = "three";
    }

    static class Derived extends Base {
        volatile int more = 4;
        volatile long big = 5;
        volatile String name = "six";

        String fields() {
            return count + " " + total + " " + held + " " + more + " " + big + " " + name;
        }
    }

    static volatile int staticCount = 10;
    static volatile long staticTotal = 20;
    static volatile String staticName = "thirty";

    static void say(String what, Object told) {
        System.out.println(what + ": " + told);
    }

    static String hex(ByteBuffer buffer) {
        StringBuilder text = new StringBuilder();
        for (int index = 0; index < buffer.capacity(); index++) {
            text.append(String.format("%02x", buffer.get(index)));
        }
        return text.toString();
    }

    public static void main(String[] args) throws Exception {
        fields();
        staticFields();
        arrays();
        buffers();
        byteArrays();
        threads();
    }

    /** 1. The fields of an object, those of its class and those of the class above it. */
    static void fields() {
        AtomicIntegerFieldUpdater<Base> count = AtomicIntegerFieldUpdater.newUpdater(Base.class, "count");
        AtomicLongFieldUpdater<Base> total = AtomicLongFieldUpdater.newUpdater(Base.class, "total");
        AtomicReferenceFieldUpdater<Base, Object> held =
                AtomicReferenceFieldUpdater.newUpdater(Base.class, Object.class, "held");
        AtomicIntegerFieldUpdater<Derived> more = AtomicIntegerFieldUpdater.newUpdater(Derived.class, "more");
        AtomicLongFieldUpdater<Derived> big = AtomicLongFieldUpdater.newUpdater(Derived.class, "big");
        AtomicReferenceFieldUpdater<Derived, String> name =
                AtomicReferenceFieldUpdater.newUpdater(Derived.class, String.class, "name");

        Derived object = new Derived();
        Derived other = new Derived();
        say("fields at first", object.fields());
        say("read", count.get(object) + " " + total.get(object) + " " + held.get(object) + " " + more.get(object)
                + " " + big.get(object) + " " + name.get(object));

        count.set(object, -7);
        total.set(object, Long.MIN_VALUE);
        held.set(object, 3.5);
        more.set(object, Integer.MAX_VALUE);
        big.set(object, -1L);
        name.set(object, null);
        say("after a write of each", object.fields());
        say("the other object", other.fields());

        say("an int set if it is as expected",
                count.compareAndSet(object, -8, 1) + " " + count.compareAndSet(object, -7, 100) + " " + object.count);
        say("a long set if it is as expected", total.compareAndSet(object, Long.MAX_VALUE, 1) + " "
                + total.compareAndSet(object, Long.MIN_VALUE, 1L << 40) + " " + object.total);
        say("a reference set if it is as expected", held.compareAndSet(object, "three", "no") + " "
                + held.compareAndSet(object, object.held, "yes") + " " + object.held);
        say("of the subclass", more.compareAndSet(object, Integer.MAX_VALUE, Integer.MIN_VALUE) + " "
                + big.compareAndSet(object, -1L, -2L) + " " + name.compareAndSet(object, null, "named") + " "
                + name.compareAndSet(object, null, "again"));
        say("added to", count.getAndAdd(object, 5) + " " + count.addAndGet(object, -200) + " "
                + total.addAndGet(object, 1L << 40) + " " + more.incrementAndGet(object) + " "
                + big.getAndDecrement(object) + " " + more.accumulateAndGet(object, 3, Math::max));
        say("exchanged", count.getAndSet(object, 0) + " " + held.getAndSet(object, "last") + " "
                + name.getAndSet(object, "end"));
        say("fields at last", object.fields());
        say("the other object", other.fields());
    }

    /** 2. The static fields of a class, by handles of them. */
    static void staticFields() throws Exception {
        MethodHandles.Lookup lookup = MethodHandles.lookup();
        VarHandle count = lookup.findStaticVarHandle(AtomicAccessExample.class, "staticCount", int.class);
        VarHandle total = lookup.findStaticVarHandle(AtomicAccessExample.class, "staticTotal", long.class);
        VarHandle name = lookup.findStaticVarHandle(AtomicAccessExample.class, "staticName", String.class);

        say("static fields read", (int) count.get() + " " + (long) total.getVolatile() + " " + (String) name.get());
        count.set(-11);
        total.setVolatile(1L << 50);
        name.set("named");
        say("after a write of each", staticCount + " " + staticTotal + " " + staticName);
        say("set if as expected", count.compareAndSet(10, 0) + " " + count.compareAndSet(-11, 12) + " "
                + total.compareAndSet(1L << 50, -3L) + " " + name.compareAndSet("named", "renamed") + " "
                + name.compareAndSet("named", "no"));
        say("added to and exchanged", (int) count.getAndAdd(30) + " " + (long) total.getAndAdd(-7L) + " "
                + (String) name.getAndSet(null));
        say("static fields at last", staticCount + " " + staticTotal + " " + staticName);
    }

    /** 3. The elements of an array, of each size of an element. */
    static void arrays() {
        AtomicIntegerArray ints = new AtomicIntegerArray(5);
        AtomicLongArray longs = new AtomicLongArray(5);
        AtomicReferenceArray<String> texts = new AtomicReferenceArray<>(5);
        for (int index = 0; index < 5; index += 2) {
            ints.set(index, -(index + 1));
            longs.set(index, (index + 1L) << 40);
            texts.set(index, "t" + index);
        }
        say("arrays", ints + " " + longs + " " + texts);
        say("set if as expected", ints.compareAndSet(2, -3, 30) + " " + ints.compareAndSet(1, -3, 30) + " "
                + longs.compareAndSet(4, 5L << 40, -5L) + " " + longs.compareAndSet(3, 1, 2) + " "
                + texts.compareAndSet(0, "t0", "first") + " " + texts.compareAndSet(1, "t0", "no") + " "
                + texts.compareAndSet(1, null, "second"));
        say("added to and exchanged", ints.getAndAdd(4, 105) + " " + ints.incrementAndGet(0) + " "
                + longs.addAndGet(0, -(1L << 40)) + " " + longs.getAndSet(2, Long.MAX_VALUE) + " "
                + texts.getAndSet(4, null));
        say("arrays at last", ints + " " + longs + " " + texts);
        try {
            ints.set(5, 1);
        } catch (IndexOutOfBoundsException refused) {
            say("past the end", refused.getMessage());
        }
    }

    /** 4. Values of each size among the bytes of an array, at any offset and in both orders. */
    static void buffers() {
        for (ByteOrder order : new ByteOrder[] {ByteOrder.BIG_ENDIAN, ByteOrder.LITTLE_ENDIAN}) {
            ByteBuffer buffer = ByteBuffer.allocate(32).order(order);
            buffer.put(0, (byte) -2);
            buffer.putShort(1, (short) 0x1234);
            buffer.putChar(3, '뻯');
            buffer.putInt(5, 0xCAFEBABE);
            buffer.putLong(9, 0x0102030405060708L);
            buffer.putFloat(17, 1.5f);
            buffer.putDouble(21, -2.25);
            say(order + " bytes", hex(buffer));
            say(order + " read", buffer.get(0) + " " + Integer.toHexString(buffer.getShort(1)) + " "
                    + Integer.toHexString(buffer.getChar(3)) + " " + Integer.toHexString(buffer.getInt(5)) + " "
                    + Long.toHexString(buffer.getLong(9)) + " " + buffer.getFloat(17) + " " + buffer.getDouble(21));
            say(order + " read across", Long.toHexString(buffer.getLong(2)) + " "
                    + Integer.toHexString(buffer.getInt(7)) + " " + Integer.toHexString(buffer.getShort(31 - 1)));
        }
        ByteBuffer words = ByteBuffer.allocate(24);
        words.asLongBuffer().put(-1L).put(1L << 33).put(7);
        words.asIntBuffer().put(1, 0x11223344);
        say("as longs and ints", hex(words));
    }

    /** 5. Arrays of bytes compared eight bytes at a time. */
    static void byteArrays() {
        StringBuilder found = new StringBuilder();
        for (int length : new int[] {0, 1, 7, 8, 9, 15, 16, 17, 64, 65}) {
            byte[] first = new byte[length];
            byte[] second = new byte[length];
            for (int index = 0; index < length; index++) {
                first[index] = (byte) (index * 7);
                second[index] = (byte) (index * 7);
            }
            found.append(length).append('=').append(Arrays.equals(first, second)).append('/')
                    .append(Arrays.mismatch(first, second));
            for (int at : new int[] {0, length / 2, length - 1}) {
                if (at >= 0 && at < length) {
                    second[at] ^= 0x40;
                    found.append('/').append(Arrays.mismatch(first, second));
                    second[at] ^= 0x40;
                }
            }
            found.append(' ');
        }
        say("equal, and where not", found.toString().trim());
        say("compared", Arrays.compare(new byte[] {1, 2, 3, 4, 5, 6, 7, 8, 9}, new byte[] {1, 2, 3, 4, 5, 6, 7, 8, -9})
                + " " + Arrays.compareUnsigned(new byte[] {1, 2, 3, 4, 5, 6, 7, 8, 9},
                        new byte[] {1, 2, 3, 4, 5, 6, 7, 8, -9}));
    }

    /** 6. Threads that add at once lose nothing. */
    static void threads() throws Exception {
        AtomicInteger number = new AtomicInteger();
        AtomicLong wide = new AtomicLong();
        AtomicIntegerArray slots = new AtomicIntegerArray(3);
        AtomicLongFieldUpdater<Derived> big = AtomicLongFieldUpdater.newUpdater(Derived.class, "big");
        Derived shared = new Derived();
        ConcurrentHashMap<String, Integer> map = new ConcurrentHashMap<>();
        Thread[] threads = new Thread[4];
        for (int index = 0; index < threads.length; index++) {
            int id = index;
            threads[index] = new Thread(() -> {
                for (int round = 0; round < 2000; round++) {
                    number.incrementAndGet();
                    wide.addAndGet(1L << 32);
                    slots.incrementAndGet(1);
                    big.incrementAndGet(shared);
                    map.merge("k" + (round % 4), 1, Integer::sum);
                    map.merge("of" + id, 1, Integer::sum);
                }
            });
            threads[index].start();
        }
        for (Thread thread : threads) {
            thread.join();
        }
        say("four threads, two thousand rounds each", number.get() + " " + (wide.get() >>> 32) + " " + slots + " "
                + shared.big + " " + new java.util.TreeMap<>(map));
    }
}
