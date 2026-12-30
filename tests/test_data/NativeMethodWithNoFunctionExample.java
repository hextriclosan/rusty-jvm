package samples.jni.nofunction;

/**
 * Native methods that no library has a function for. A call of one throws an
 * UnsatisfiedLinkError that tells the method as the source has it, the program catches it,
 * and goes on. A second call of the same method throws again.
 */
public class NativeMethodWithNoFunctionExample {
    static native int count(long from, String[] names);

    native void touch();

    static native double[][] table(char key, Object any, byte[] bytes, boolean exact);

    public static void main(String[] args) {
        for (int i = 0; i < 2; i++) {
            try {
                System.out.println(count(1L, null));
            } catch (UnsatisfiedLinkError e) {
                print(e);
            }
        }
        try {
            new NativeMethodWithNoFunctionExample().touch();
        } catch (UnsatisfiedLinkError e) {
            print(e);
        }
        try {
            System.out.println(table('k', null, null, true).length);
        } catch (UnsatisfiedLinkError e) {
            print(e);
        }
        System.out.println("done");
    }

    // what was thrown, and the frame on top of its stack trace: the native method itself
    static void print(UnsatisfiedLinkError e) {
        StackTraceElement[] trace = e.getStackTrace();
        System.out.println(e + " | " + trace[0].getMethodName() + ", native: "
                + trace[0].isNativeMethod() + ", frames: " + trace.length);
    }
}
