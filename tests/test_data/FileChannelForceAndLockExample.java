package samples.nio.filechannelforceandlock;

import java.io.IOException;
import java.io.InputStream;
import java.nio.ByteBuffer;
import java.nio.channels.FileChannel;
import java.nio.channels.FileLock;
import java.nio.channels.OverlappingFileLockException;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.nio.file.StandardOpenOption;

/**
 * What a file channel does beside reading and writing at its place: it writes at a place that
 * is given, has the system write the file to the device, locks a part of the file, and tells
 * how much of the file is left to read.
 */
public class FileChannelForceAndLockExample {
    public static void main(String[] args) throws IOException {
        Path path = Path.of(args[0]);

        try (FileChannel channel = FileChannel.open(path, StandardOpenOption.CREATE,
                StandardOpenOption.READ, StandardOpenOption.WRITE)) {
            // writes at a place, which leaves the place of the channel where it is
            channel.write(bytes("0123456789"));
            int written = channel.write(bytes("abc"), 3);
            written += channel.write(ByteBuffer.allocateDirect(2).put((byte) 'X').put((byte) 'Y').flip(), 10);
            System.out.println("written at a place: " + written + ", the channel is at "
                    + channel.position() + " of " + channel.size());

            // the content, and the content with what the system knows of the file
            channel.force(false);
            channel.force(true);
            System.out.println("forced: " + text(channel));

            // a lock of the whole file, for this channel alone
            FileLock whole = channel.lock();
            System.out.println("whole: valid " + whole.isValid() + ", shared " + whole.isShared()
                    + ", from " + whole.position() + ", size " + (whole.size() == Long.MAX_VALUE ? "all" : whole.size()));
            // another channel of the same file cannot have a lock on a part of it
            try (FileChannel other = FileChannel.open(path, StandardOpenOption.READ, StandardOpenOption.WRITE)) {
                try {
                    other.tryLock(2, 4, false);
                    System.out.println("the other channel has a lock");
                } catch (OverlappingFileLockException e) {
                    System.out.println("the other channel: " + e.getClass().getSimpleName());
                }
                whole.release();
                System.out.println("released: valid " + whole.isValid());

                // two parts that do not meet, one of them shared
                FileLock first = other.tryLock(2, 4, false);
                FileLock second = channel.lock(6, 4, true);
                System.out.println("first: from " + first.position() + ", size " + first.size()
                        + ", shared " + first.isShared() + ", overlaps 0..3 " + first.overlaps(0, 3)
                        + ", overlaps 6..9 " + first.overlaps(6, 4));
                System.out.println("second: from " + second.position() + ", size " + second.size()
                        + ", shared " + second.isShared());
                try {
                    channel.tryLock(5, 2, true);
                    System.out.println("a third lock");
                } catch (OverlappingFileLockException e) {
                    System.out.println("a part that meets both: " + e.getClass().getSimpleName());
                }
                second.close();
                first.release();
                System.out.println("after the release: " + first.isValid() + " " + second.isValid());
            }
            // the lock of a channel goes with the channel
            FileLock last = channel.tryLock();
            System.out.println("last: valid " + last.isValid());
            channel.close();
            System.out.println("the channel is closed: valid " + last.isValid());
        }

        // how much of a file a stream of its channel has left
        try (InputStream in = Files.newInputStream(path)) {
            System.out.print("available: " + in.available());
            in.read();
            System.out.print(", after one byte " + in.available());
            in.skip(8);
            System.out.print(", after eight more " + in.available());
            in.readAllBytes();
            System.out.println(", at the end " + in.available());
        }
        System.out.println("the file: " + Files.readString(path));
    }

    private static ByteBuffer bytes(String text) {
        return ByteBuffer.wrap(text.getBytes(StandardCharsets.US_ASCII));
    }

    private static String text(FileChannel channel) throws IOException {
        ByteBuffer buffer = ByteBuffer.allocate((int) channel.size());
        channel.read(buffer, 0);
        return new String(buffer.array(), StandardCharsets.US_ASCII);
    }
}
