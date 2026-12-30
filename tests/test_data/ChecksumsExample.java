package samples.util.zip;

import java.io.ByteArrayInputStream;
import java.io.ByteArrayOutputStream;
import java.io.IOException;
import java.nio.ByteBuffer;
import java.nio.charset.StandardCharsets;
import java.util.function.Supplier;
import java.util.zip.Adler32;
import java.util.zip.CRC32;
import java.util.zip.CRC32C;
import java.util.zip.CheckedInputStream;
import java.util.zip.Checksum;
import java.util.zip.GZIPInputStream;
import java.util.zip.GZIPOutputStream;

/** The checksums of {@code java.util.zip}, with each way to give them bytes. */
public class ChecksumsExample {
    public static void main(String[] args) throws IOException {
        byte[] data = new byte[100_000];
        for (int i = 0; i < data.length; i++) {
            data[i] = (byte) (i * 31 + (i >> 8));
        }

        show("CRC32", CRC32::new, data);
        show("CRC32C", CRC32C::new, data);
        show("Adler32", Adler32::new, data);

        readAGzipStream(data);
    }

    private static void show(String name, Supplier<Checksum> maker, byte[] data) {
        Checksum sum = maker.get();
        System.out.println(name + " of nothing: " + hex(sum));

        for (byte b : "123456789".getBytes(StandardCharsets.US_ASCII)) {
            sum.update(b);
        }
        System.out.println(name + " byte by byte: " + hex(sum));

        sum.reset();
        sum.update(-1);
        sum.update(0x1FF);
        System.out.println(name + " of the low byte of an int: " + hex(sum));

        sum.reset();
        sum.update(data, 0, data.length);
        System.out.println(name + " of an array: " + hex(sum));

        sum.reset();
        sum.update(data, 10, 500);
        sum.update(data[510]);
        sum.update(data, 511, data.length - 511);
        System.out.println(name + " of parts of an array: " + hex(sum));

        ByteBuffer onHeap = ByteBuffer.wrap(data).position(10);
        sum.reset();
        sum.update(onHeap);
        System.out.println(name + " of a buffer: " + hex(sum) + ", remaining " + onHeap.remaining());

        ByteBuffer direct = ByteBuffer.allocateDirect(data.length).put(data).flip().position(10);
        sum.reset();
        sum.update(direct);
        System.out.println(name + " of a direct buffer: " + hex(sum) + ", remaining " + direct.remaining());

        try {
            sum.update(data, data.length - 1, 2);
        } catch (ArrayIndexOutOfBoundsException e) {
            System.out.println(name + " out of the array: " + e.getMessage());
        }
    }

    private static void readAGzipStream(byte[] data) throws IOException {
        ByteArrayOutputStream packed = new ByteArrayOutputStream();
        try (GZIPOutputStream out = new GZIPOutputStream(packed)) {
            out.write(data);
        }

        CheckedInputStream in = new CheckedInputStream(
                new GZIPInputStream(new ByteArrayInputStream(packed.toByteArray())), new CRC32());
        int first = in.read();
        byte[] rest = in.readAllBytes();
        System.out.println("gzip: " + first + ", " + rest.length + " more, " + hex(in.getChecksum()));
    }

    private static String hex(Checksum sum) {
        return Long.toHexString(sum.getValue());
    }
}
