package samples.gc;

import java.lang.invoke.MethodHandle;
import java.lang.invoke.MethodHandles;
import java.lang.invoke.MethodType;
import java.lang.ref.WeakReference;
import java.lang.reflect.Constructor;
import java.util.Arrays;

/**
 * What is allocated for Java by other means than an instruction is held to the limit of the heap
 * all the same, 32 megabytes here: the arrays, strings and objects native code asks the JNI for,
 * and the objects reflection and a method handle make with a constructor. The heap is collected
 * when it is full of them, and when what is kept leaves no room, there is an OutOfMemoryError.
 * What the VM makes by itself for native code is collected under that code as well.
 */
public class GcNativeAllocationExample {
    static final int MB = 1 << 20;

    static {
        System.loadLibrary("jni_test_lib");
    }

    /** Half a kilobyte of fields. */
    static class Wide {
        int narrow;
        long a0, a1, a2, a3, a4, a5, a6, a7, b0, b1, b2, b3, b4, b5, b6, b7;
        long c0, c1, c2, c3, c4, c5, c6, c7, d0, d1, d2, d3, d4, d5, d6, d7;
        long e0, e1, e2, e3, e4, e5, e6, e7, f0, f1, f2, f3, f4, f5, f6, f7;
        long g0, g1, g2, g3, g4, g5, g6, g7, h0, h1, h2, h3, h4, h5, h6, h7;

        Wide() {
            a0 = 1;
        }
    }

    /** Makes `megabytes` arrays of a megabyte, dropping each for the next; how many it made. */
    private static native int makeAndDrop(int megabytes);

    /**
     * Has the VM make a Field of the int field `name` of the class `of`, `times` times over, and
     * drops each for the next; whether the heap was collected meanwhile.
     */
    private static native boolean collectedUnderFields(Class<?> of, String name, int times);

    private static native String newString(int length);

    private static native byte[] newBytes(int length);

    private static native int[] newInts(int length);

    private static native Object[] newObjects(Class<?> of, int length);

    /**
     * Fills `kept` with new objects of the class `of`, made with its constructor if `construct`
     * says so, until one is not to be had: `made[0]` of them.
     */
    private static native void fill(Class<?> of, Object[] kept, boolean construct, int[] made);

    interface Maker {
        Object make() throws Throwable;
    }

    /**
     * What `maker` ends with, whatever that is wrapped in. It may be for want of room, so `release`
     * makes some before anything is said about it.
     */
    static String endOf(Maker maker, Runnable release) {
        try {
            maker.make();
            return "nothing";
        } catch (Throwable e) {
            release.run();
            Throwable cause = e;
            while (cause.getCause() != null) {
                cause = cause.getCause();
            }
            return cause.getClass().getSimpleName() + ": " + cause.getMessage();
        }
    }

    static String endOf(Maker maker) {
        return endOf(maker, () -> { });
    }

    /** Makes objects with `maker`, and keeps them all in `kept`, until one is not to be had. */
    static String keptUntilFull(Object[] kept, Maker maker) {
        int[] made = {0};
        String end = endOf(() -> {
            for (int i = 0; i < kept.length; i++) {
                kept[i] = maker.make();
                made[0]++;
            }
            return null;
        }, () -> Arrays.fill(kept, null));
        return end + ", after some " + (made[0] > 0);
    }

    public static void main(String[] args) throws Throwable {
        Constructor<Wide> constructor = Wide.class.getDeclaredConstructor();
        MethodHandle handle = MethodHandles.lookup().findConstructor(Wide.class, MethodType.methodType(void.class));
        Object[] kept = new Object[60_000];
        int[] made = {0};
        // each of the ways once with room to spare: what it takes to set them up is not the point
        fill(Wide.class, new Object[1], true, new int[1]);
        fill(Wide.class, new Object[1], false, new int[1]);
        Wide first = constructor.newInstance();
        Wide second = (Wide) handle.invoke();

        WeakReference<Object> dropped = new WeakReference<>(new Object());
        int megabytes = makeAndDrop(64);
        System.out.println("native code made and dropped megabytes with no word to Java: " + megabytes
                + ", and the heap was collected under it: " + (dropped.get() == null));

        System.out.println("more bytes than there is room for: " + endOf(() -> newBytes(64 * MB)));
        System.out.println("a string there is no room for: " + endOf(() -> newString(24 * MB)));
        System.out.println("more ints than an array may have: " + endOf(() -> newInts(Integer.MAX_VALUE)));
        System.out.println("more references than an array may have: "
                + endOf(() -> newObjects(String.class, Integer.MAX_VALUE - 1)));
        System.out.println("an array of less than none: " + endOf(() -> newObjects(String.class, -1)));

        // Arrays that stay, until there is room for no more of them. The last is given up again,
        // and into the little room that makes, native code has the VM make more than fits there.
        // Then a few more are given up: that megabyte is the room there is from here on.
        byte[][] ballast = new byte[256][];
        int[] arrays = {0};
        boolean[] collected = {false};
        String full = endOf(() -> {
            for (; arrays[0] < ballast.length; arrays[0]++) {
                ballast[arrays[0]] = new byte[MB / 4];
            }
            return null;
        }, () -> {
            ballast[arrays[0] - 1] = null;
            collected[0] = collectedUnderFields(Wide.class, "narrow", 10_000);
            Arrays.fill(ballast, arrays[0] - 4, arrays[0], null);
        });
        System.out.println("the heap filled up to: " + full);
        System.out.println("and collected under native code when the VM made more for it: " + collected[0]);

        String allocated = endOf(() -> {
            fill(Wide.class, kept, false, made);
            return null;
        }, () -> Arrays.fill(kept, null));
        System.out.println("objects native code allocated until: " + allocated + ", after some " + (made[0] > 0));

        made[0] = 0;
        String constructed = endOf(() -> {
            fill(Wide.class, kept, true, made);
            return null;
        }, () -> Arrays.fill(kept, null));
        System.out.println("objects native code constructed until: " + constructed + ", after some " + (made[0] > 0));

        System.out.println("objects made by reflection until: " + keptUntilFull(kept, constructor::newInstance));
        System.out.println("objects made by a method handle until: " + keptUntilFull(kept, () -> (Wide) handle.invoke()));
        System.out.println("and with the objects dropped, there is room again: "
                + (first.a0 + second.a0 + new Wide().a0 + arrays[0] > 3));
    }
}
