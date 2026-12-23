package samples.gc;

/**
 * Tells whether the VM collects garbage without being asked to. Only a weak global JNI reference
 * refers to an object, which does not keep it; the program then runs through many safepoint polls
 * without calling System.gc(), and looks whether the object is still there.
 */
public class GcStressExample {
    static {
        System.loadLibrary("jni_test_lib");
    }

    private static native void keepWeakly(Object object);

    private static native Object kept();

    public static void main(String[] args) {
        keepWeakly(new Object());
        long sum = 0;
        for (int i = 0; i < 10_000; i++) {
            sum += i;
        }
        System.out.println("counted to " + sum + ", and the object nothing holds is "
                + (kept() == null ? "gone" : "still there"));
    }
}
