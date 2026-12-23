package samples.javacore.loadlibrary.references;

import java.util.Arrays;

public class JniReferencesDemo {
    static {
        System.loadLibrary("jni_test_lib");
    }

    // the kinds, as GetObjectRefType numbers them
    private static final int LOCAL = 1;
    private static final int GLOBAL = 2;
    private static final int WEAK_GLOBAL = 3;

    private static native int[] refTypes(Object object);

    private static native int[] sameObject(Object object, Object other);

    private static native void keep(Object object, int kind);

    private static native int keptRefType();

    private static native int keptIs(Object object);

    private static native Object kept();

    private static native void deleteKept(int kind);

    private static native int[] frames(Object object);

    private static native int[] capacities();

    private static native int manyLocals(Object object, int count);

    private static native int nested(Object object, int depth);

    private static native int[] confined(Object object);

    private static int reenter(Object object, int depth) {
        return nested(object, depth);
    }

    private static void fail() {
        throw new IllegalStateException("thrown into native code");
    }

    private static int keptRefTypeOnAnotherThread() throws InterruptedException {
        int[] refType = new int[1];
        Thread thread = new Thread(() -> refType[0] = keptRefType());
        thread.start();
        thread.join();
        return refType[0];
    }

    private static void keepAndLookAt(String name, int kind, Object object) {
        keep(object, kind);
        System.out.println(name + " kept: type=" + keptRefType() + " same=" + keptIs(object)
                + " other=" + keptIs(new Object()) + " returned=" + (kept() == object));
        deleteKept(kind);
        System.out.println(name + " deleted: type=" + keptRefType());
    }

    public static void main(String[] args) {
        Object object = new Object();

        System.out.println("argument, local, global, weak global, and those deleted: "
                + Arrays.toString(refTypes(object)));
        System.out.println("each its own, all to the object, none to another, none to nothing, null is null: "
                + Arrays.toString(sameObject(object, new Object())));

        keepAndLookAt("global", GLOBAL, object);
        keepAndLookAt("weak global", WEAK_GLOBAL, object);
        keep(object, LOCAL);
        System.out.println("local kept past its call: type=" + keptRefType());
        keep(null, GLOBAL);
        System.out.println("global to null: type=" + keptRefType() + " returned=" + kept());

        System.out.println("frames: " + Arrays.toString(frames(object)));
        System.out.println("capacities: " + Arrays.toString(capacities()));
        System.out.println("local references made in one call: " + manyLocals(object, 100_000));
        System.out.println("local of a call that came back three times: " + nested(object, 3));
        System.out.println("local on another thread, and on its own: "
                + Arrays.toString(confined(object)));

        // what only a weak global reference refers to is garbage, and the reference finds null
        keep(new Object(), WEAK_GLOBAL);
        System.gc();
        System.out.println("weak global to garbage, after a collection: type=" + keptRefType()
                + " null=" + keptIs(null));
        deleteKept(WEAK_GLOBAL);
        keep(object, WEAK_GLOBAL);
        System.gc();
        System.out.println("weak global to an object still held, after a collection: type="
                + keptRefType() + " same=" + keptIs(object));
        deleteKept(WEAK_GLOBAL);
        // a global reference is enough to hold an object
        keep(new Object(), GLOBAL);
        System.gc();
        System.out.println("global to an object nothing else holds, after a collection: type="
                + keptRefType() + " null=" + keptIs(null));
        deleteKept(GLOBAL);

        // a call starts with a clean frame, whatever the ones before it left behind
        System.out.println("after all that: " + Arrays.toString(refTypes(object)));
    }
}
