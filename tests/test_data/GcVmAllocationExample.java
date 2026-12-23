package samples.gc;

/**
 * What the VM allocates for itself goes on the heap whatever room there is, and is collected at
 * the next poll of the interpreter once it has taken the heap past its capacity. The stack trace
 * of an exception is such an allocation. Here one is filled in again and again, with enough
 * frames on the stack for all of it to come to some 7 megabytes, while no instruction allocates
 * anything.
 */
public class GcVmAllocationExample {
    static final int FRAMES = 40;
    static final int TIMES = 8000;

    /** Fills in the stack trace of `throwable` many times, `frames` calls further down. */
    static int fill(Throwable throwable, int frames) {
        if (frames > 0) {
            return fill(throwable, frames - 1);
        }
        int filled = 0;
        for (int i = 0; i < TIMES; i++) {
            throwable.fillInStackTrace();
            filled++;
        }
        return filled;
    }

    public static void main(String[] args) {
        System.out.println("stack traces filled in: " + fill(new Throwable(), FRAMES));
    }
}
