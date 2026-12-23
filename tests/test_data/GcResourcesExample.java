package samples.gc;

import java.io.File;
import java.io.FileInputStream;
import java.io.FileOutputStream;
import java.io.FileWriter;
import java.io.IOException;
import java.io.RandomAccessFile;
import java.nio.ByteBuffer;
import java.nio.MappedByteBuffer;
import java.nio.channels.FileChannel;
import java.nio.file.StandardOpenOption;
import java.util.ArrayList;
import java.util.List;
import java.util.zip.Deflater;
import java.util.zip.Inflater;

/**
 * What the class library holds outside the heap for an object, it gives back once the object is
 * collected: a stream that was never closed has its file closed, a mapped buffer is unmapped, a
 * direct buffer and an inflater have their memory freed. Its cleaners do that, which the
 * collector sets off by clearing their phantom references.
 */
public class GcResourcesExample {
    /** How many files the process has open, where the system tells; -1 where it does not. */
    static int descriptors() {
        String[] open = new File("/dev/fd").list();
        return open == null ? -1 : open.length;
    }

    /**
     * Opens `file` four ways and closes none of them, and takes memory it does not give back.
     * What it opened and took is `held` for the caller to drop.
     */
    static int leaveOpen(File file, List<Object> held) throws IOException {
        FileInputStream in = new FileInputStream(file);
        FileOutputStream out = new FileOutputStream(file, true);
        out.write('!');
        RandomAccessFile random = new RandomAccessFile(file, "rw");
        MappedByteBuffer mapped = random.getChannel().map(FileChannel.MapMode.READ_WRITE, 0, 16);
        mapped.put(1, (byte) 'm');
        FileChannel channel = FileChannel.open(file.toPath(), StandardOpenOption.READ);
        ByteBuffer direct = ByteBuffer.allocateDirect(1 << 16);
        channel.read(direct);
        Inflater inflater = new Inflater();
        Deflater deflater = new Deflater();
        deflater.setLevel(Deflater.BEST_SPEED);
        held.addAll(List.of(in, out, random, mapped, channel, direct, inflater, deflater));
        return in.read() + mapped.get(1) + direct.get(1) + inflater.getRemaining();
    }

    public static void main(String[] args) throws Exception {
        File file = File.createTempFile("left-open", ".txt");
        try (FileWriter writer = new FileWriter(file)) {
            writer.write("0123456789abcdef");
        }

        int before = descriptors();
        List<Object> held = new ArrayList<>();
        int read = 0;
        for (int i = 0; i < 5; i++) {
            read += leaveOpen(file, held);
        }
        int leftOpen = descriptors();
        held = null;

        // where the files cannot be counted, the file tells: it cannot be deleted while mapped
        long length = file.length();
        int after;
        boolean deleted;
        long deadline = System.nanoTime() + 60_000_000_000L;
        do {
            System.gc();
            Thread.sleep(20);
            after = descriptors();
            deleted = after <= before && file.delete();
        } while (!deleted && System.nanoTime() < deadline);

        System.out.println("read through what was left open: " + read);
        System.out.println("files left open: " + (before < 0 || leftOpen >= before + 20)
                + ", and closed once the streams were collected: " + (after <= before));
        System.out.println("the file is as it was written: " + length + " bytes, deleted " + deleted);
    }
}
