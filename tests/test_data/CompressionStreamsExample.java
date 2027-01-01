package samples.zlib.compressionstreams;

import java.io.ByteArrayOutputStream;
import java.nio.ByteBuffer;
import java.util.Arrays;
import java.util.Random;
import java.util.zip.Adler32;
import java.util.zip.DataFormatException;
import java.util.zip.Deflater;
import java.util.zip.Inflater;

/** {@code Deflater} and {@code Inflater}: buffers, levels, checksums, dictionaries, errors. */
public class CompressionStreamsExample {
    private static final byte[] TEXT = "a stream of words, a stream of bytes, a stream of words".getBytes();

    public static void main(String[] args) throws Exception {
        again();
        buffers();
        levels();
        dictionaries();
        flushes();
        errors();
    }

    private static void again() throws DataFormatException {
        System.out.println("-- again after a reset");
        try (Deflater deflater = new Deflater(); Inflater inflater = new Inflater()) {
            System.out.println("no bytes: " + deflater.getAdler() + ", " + inflater.getAdler());
            byte[] first = null;
            for (int round = 0; round < 3; round++) {
                byte[] compressed = compress(deflater, TEXT);
                Adler32 sum = new Adler32();
                sum.update(TEXT);
                System.out.println("checksum: " + (deflater.getAdler() == (int) sum.getValue()));
                System.out.println("read: " + deflater.getTotalIn() + ", all written: "
                        + (deflater.getBytesWritten() == compressed.length));
                first = first == null ? compressed : first;
                System.out.println("same: " + Arrays.equals(first, compressed));
                byte[] back = expand(inflater, compressed, TEXT.length);
                System.out.println(new String(back) + ", " + (inflater.getAdler() == (int) sum.getValue()));
                deflater.reset();
                inflater.reset();
                System.out.println("after: " + deflater.getAdler() + ", " + inflater.getAdler() + ", "
                        + deflater.getBytesRead() + ", " + deflater.finished());
            }
        }
    }

    private static void buffers() throws DataFormatException {
        System.out.println("-- buffers");
        for (boolean directInput : new boolean[] {false, true}) {
            for (boolean directOutput : new boolean[] {false, true}) {
                ByteBuffer plain = buffer(directInput, TEXT.length + 4).position(3);
                plain.put(TEXT).flip().position(3);
                ByteBuffer compressed = buffer(directOutput, 200).position(5);
                try (Deflater deflater = new Deflater(Deflater.BEST_SPEED, true)) {
                    deflater.setInput(plain);
                    deflater.finish();
                    int written = deflater.deflate(compressed);
                    System.out.println("compressed: " + (written == compressed.position() - 5)
                            + ", left " + plain.remaining() + ", finished " + deflater.finished());
                }
                compressed.flip().position(5);
                ByteBuffer back = buffer(directInput, 100).position(1);
                try (Inflater inflater = new Inflater(true)) {
                    inflater.setInput(compressed);
                    int written = inflater.inflate(back);
                    System.out.println("expanded: " + written + ", left " + compressed.remaining()
                            + ", finished " + inflater.finished());
                }
                byte[] bytes = new byte[back.flip().position(1).remaining()];
                back.get(bytes);
                System.out.println(new String(bytes));
            }
        }
    }

    private static void levels() throws DataFormatException {
        System.out.println("-- levels");
        byte[] data = new byte[20_000];
        Random random = new Random(7);
        for (int i = 0; i < data.length; i++) {
            data[i] = (byte) ('a' + random.nextInt(4));
        }
        try (Deflater deflater = new Deflater(); Inflater inflater = new Inflater()) {
            deflater.setLevel(Deflater.NO_COMPRESSION);
            int stored = compress(deflater, data).length;
            System.out.println("stored: " + (stored > data.length));
            for (int level = -1; level <= 9; level++) {
                for (int strategy = 0; strategy <= 2; strategy++) {
                    deflater.reset();
                    deflater.setLevel(level);
                    deflater.setStrategy(strategy);
                    byte[] compressed = compress(deflater, data);
                    inflater.reset();
                    boolean same = Arrays.equals(data, expand(inflater, compressed, data.length));
                    System.out.println(level + ", " + strategy + ": " + same + ", smaller "
                            + (compressed.length < stored));
                }
            }

            // another level in the middle of a stream
            deflater.reset();
            inflater.reset();
            deflater.setLevel(9);
            ByteArrayOutputStream out = new ByteArrayOutputStream();
            byte[] room = new byte[1000];
            deflater.setInput(data, 0, 10_000);
            while (!deflater.needsInput()) {
                out.write(room, 0, deflater.deflate(room));
            }
            deflater.setLevel(0);
            deflater.setInput(data, 10_000, 10_000);
            deflater.finish();
            while (!deflater.finished()) {
                out.write(room, 0, deflater.deflate(room));
            }
            byte[] back = expand(inflater, out.toByteArray(), data.length);
            System.out.println("in the middle: " + Arrays.equals(data, back) + ", "
                    + (out.size() > 10_000 && out.size() < stored));
        }
    }

    private static void dictionaries() throws DataFormatException {
        System.out.println("-- dictionaries");
        byte[] dictionary = "a stream of words and bytes".getBytes();
        ByteBuffer direct = ByteBuffer.allocateDirect(dictionary.length).put(dictionary).flip();
        try (Deflater deflater = new Deflater(); Inflater inflater = new Inflater()) {
            int plain = compress(deflater, TEXT).length;
            for (boolean isDirect : new boolean[] {false, true}) {
                deflater.reset();
                inflater.reset();
                if (isDirect) {
                    deflater.setDictionary(direct);
                    System.out.println("left: " + direct.remaining());
                    direct.rewind();
                } else {
                    deflater.setDictionary(dictionary);
                }
                int sum = deflater.getAdler();
                byte[] compressed = compress(deflater, TEXT);
                System.out.println("smaller: " + (compressed.length < plain));
                byte[] back = new byte[TEXT.length];
                inflater.setInput(compressed);
                System.out.println("expanded: " + inflater.inflate(back) + ", needs one: "
                        + inflater.needsDictionary() + ", " + (inflater.getAdler() == sum));
                try {
                    inflater.setDictionary(TEXT);
                } catch (IllegalArgumentException e) {
                    System.out.println("another: " + e.getMessage());
                }
                if (isDirect) {
                    inflater.setDictionary(direct);
                } else {
                    inflater.setDictionary(dictionary);
                }
                System.out.println("expanded: " + inflater.inflate(back) + ", " + new String(back));
            }
            inflater.reset();
            try {
                inflater.setDictionary(dictionary);
            } catch (IllegalArgumentException e) {
                System.out.println("not asked for: " + e);
            }
            deflater.reset();
            compress(deflater, TEXT);
            try {
                deflater.setDictionary(dictionary);
            } catch (IllegalArgumentException e) {
                System.out.println("too late: " + e);
            }
        }
    }

    private static void flushes() throws DataFormatException {
        System.out.println("-- flushes");
        try (Deflater deflater = new Deflater(); Inflater inflater = new Inflater()) {
            byte[] room = new byte[200];
            byte[] back = new byte[200];
            for (int flush : new int[] {Deflater.SYNC_FLUSH, Deflater.FULL_FLUSH}) {
                deflater.setInput(TEXT);
                int written = deflater.deflate(room, 0, room.length, flush);
                inflater.setInput(room, 0, written);
                System.out.println("expanded: " + inflater.inflate(back) + ", finished " + inflater.finished());
            }
            System.out.println("no input: " + inflater.inflate(back) + ", " + inflater.needsInput());
        }
    }

    private static void errors() {
        System.out.println("-- errors");
        byte[] compressed;
        try (Deflater deflater = new Deflater()) {
            compressed = compress(deflater, TEXT);
        }
        byte[] wrongSum = compressed.clone();
        wrongSum[wrongSum.length - 1]++;
        fail("no header", "garbage".getBytes(), false);
        fail("no such block", new byte[] {7, 7, 7}, true);
        fail("a wrong length", new byte[] {1, 2, 3, 4, 5}, true);
        fail("a wrong checksum", wrongSum, false);
        try (Inflater inflater = new Inflater()) {
            inflater.setInput(compressed, 0, compressed.length - 6);
            System.out.println("cut: " + (inflater.inflate(new byte[100]) > 0) + ", " + inflater.finished()
                    + ", " + inflater.needsInput());
        } catch (DataFormatException e) {
            System.out.println("cut: " + e);
        }
        Inflater closed = new Inflater();
        closed.end();
        try {
            closed.getAdler();
        } catch (RuntimeException e) {
            System.out.println("closed: " + e);
        }
    }

    private static void fail(String name, byte[] input, boolean nowrap) {
        try (Inflater inflater = new Inflater(nowrap)) {
            inflater.setInput(input);
            try {
                System.out.println(name + ": " + inflater.inflate(new byte[100]));
            } catch (DataFormatException e) {
                System.out.println(name + ": " + e + ", read " + inflater.getBytesRead()
                        + ", written " + inflater.getBytesWritten() + ", left " + inflater.getRemaining());
            }
        }
    }

    private static byte[] compress(Deflater deflater, byte[] data) {
        deflater.setInput(data);
        deflater.finish();
        ByteArrayOutputStream out = new ByteArrayOutputStream();
        byte[] room = new byte[700];
        while (!deflater.finished()) {
            out.write(room, 0, deflater.deflate(room));
        }
        return out.toByteArray();
    }

    private static byte[] expand(Inflater inflater, byte[] data, int length) throws DataFormatException {
        inflater.setInput(data);
        byte[] back = new byte[length + 1];
        int count = 0;
        while (!inflater.finished()) {
            count += inflater.inflate(back, count, Math.min(900, back.length - count));
        }
        return Arrays.copyOf(back, count);
    }

    private static ByteBuffer buffer(boolean direct, int size) {
        return direct ? ByteBuffer.allocateDirect(size) : ByteBuffer.allocate(size);
    }
}
