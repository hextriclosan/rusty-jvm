package samples.gc;

/** Three times a heap of 8 megabytes in arrays nothing keeps, and a collection asked for. */
public class GcLogExample {
    public static void main(String[] args) {
        long bytes = 0;
        for (int i = 0; i < 24; i++) {
            byte[] block = new byte[1 << 20];
            bytes += block.length;
        }
        System.gc();
        System.out.println("allocated " + bytes + " bytes");
    }
}
