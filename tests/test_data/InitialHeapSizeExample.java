package samples.runtime.maxmemory;

/**
 * What the heap starts with, which is what -Xms sets: Runtime.totalMemory() tells it. The heap
 * grows past it with what the program keeps, and comes back to it, but never goes below.
 */
public class InitialHeapSizeExample {
    public static void main(String[] args) {
        Runtime runtime = Runtime.getRuntime();
        long atStart = runtime.totalMemory();
        System.gc();
        long afterACollection = runtime.totalMemory();

        // more than the heap starts with has to stay, where the heap may hold that much
        boolean mayGrow = runtime.maxMemory() - atStart >= 8 << 20;
        byte[][] kept = new byte[mayGrow ? (int) (atStart >> 20) + 4 : 1][];
        for (int i = 0; i < kept.length; i++) {
            kept[i] = new byte[1 << 20];
        }
        System.gc();
        long grown = runtime.totalMemory();
        kept[0][0] = 1;
        kept = null;
        System.gc();
        long shrunk = runtime.totalMemory();

        System.out.println("starts with " + atStart + " of at most " + runtime.maxMemory());
        System.out.println("stays there with nothing to keep: " + (afterACollection == atStart));
        System.out.println("grows with what is kept: " + (grown > atStart && grown <= runtime.maxMemory()));
        System.out.println("and comes back, to no less than it started with: " + (shrunk == atStart));
    }
}
