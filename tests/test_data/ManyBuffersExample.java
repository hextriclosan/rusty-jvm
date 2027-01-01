package samples.javacore.nio.manybuffers;

import java.io.IOException;
import java.nio.ByteBuffer;
import java.nio.channels.FileChannel;
import java.nio.file.Files;
import java.nio.file.Path;
import java.nio.file.StandardOpenOption;
import java.util.Arrays;

/** {@code FileChannel} with arrays of buffers. */
public class ManyBuffersExample {
    public static void main(String[] args) throws IOException {
        Path file = Files.createTempFile("many-buffers", ".txt");
        try {
            try (FileChannel channel = FileChannel.open(file, StandardOpenOption.WRITE)) {
                ByteBuffer[] parts = {text("one "), direct("two "), text(""), text("three "), direct("four")};
                System.out.println("written: " + channel.write(parts) + ", at " + channel.position() + ", left "
                        + Arrays.stream(parts).mapToInt(ByteBuffer::remaining).sum());
                ByteBuffer[] some = {text("no"), text(", five"), text(", six"), text("no")};
                System.out.println("written: " + channel.write(some, 1, 2));
            }
            try (FileChannel channel = FileChannel.open(file, StandardOpenOption.APPEND)) {
                System.out.println("added: " + channel.write(new ByteBuffer[] {text(", "), direct("seven")}));
            }
            System.out.println(Files.readString(file));
            try (FileChannel channel = FileChannel.open(file)) {
                ByteBuffer[] parts = {ByteBuffer.allocate(4), ByteBuffer.allocateDirect(4), ByteBuffer.allocate(100)};
                System.out.println("read: " + channel.read(parts));
                for (ByteBuffer part : parts) {
                    byte[] bytes = new byte[part.flip().remaining()];
                    part.get(bytes);
                    System.out.println("  " + new String(bytes));
                }
                Arrays.stream(parts).forEach(ByteBuffer::clear);
                System.out.println("at the end: " + channel.read(parts));
            }
            try (FileChannel channel = FileChannel.open(file, StandardOpenOption.WRITE, StandardOpenOption.READ,
                    StandardOpenOption.TRUNCATE_EXISTING)) {
                ByteBuffer[] parts = new ByteBuffer[3000];
                Arrays.setAll(parts, i -> text(i % 10 + ""));
                long sum = 0;
                while (sum < parts.length) {
                    sum += channel.write(parts);
                }
                System.out.println("parts: " + sum + ", " + channel.size());
                channel.position(1995);
                ByteBuffer end = ByteBuffer.allocate(8);
                channel.read(new ByteBuffer[] {end});
                System.out.println(new String(end.array()));
            }
        } finally {
            Files.delete(file);
        }
    }

    private static ByteBuffer text(String text) {
        return ByteBuffer.wrap(text.getBytes());
    }

    private static ByteBuffer direct(String text) {
        return ByteBuffer.allocateDirect(text.length()).put(text.getBytes()).flip();
    }
}
