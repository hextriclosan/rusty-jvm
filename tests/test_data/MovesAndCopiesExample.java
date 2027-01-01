package samples.javacore.nio.movesandcopies;

import java.io.IOException;
import java.nio.ByteBuffer;
import java.nio.channels.FileChannel;
import java.nio.file.DirectoryNotEmptyException;
import java.nio.file.FileAlreadyExistsException;
import java.nio.file.Files;
import java.nio.file.NoSuchFileException;
import java.nio.file.Path;
import java.nio.file.StandardCopyOption;
import java.nio.file.attribute.BasicFileAttributes;
import java.util.Comparator;
import java.util.stream.Stream;

/** {@code Files.move} and {@code Files.copy} of files and directories. */
public class MovesAndCopiesExample {
    private static Path root;

    public static void main(String[] args) throws IOException {
        root = Files.createTempDirectory("moves-and-copies");
        try {
            copies();
            moves();
            directories();
        } finally {
            try (Stream<Path> files = Files.walk(root)) {
                for (Path file : files.sorted(Comparator.reverseOrder()).toList()) {
                    Files.delete(file);
                }
            }
        }
    }

    private static void copies() throws IOException {
        System.out.println("-- copies");
        Path one = Files.writeString(root.resolve("one"), "the first");
        Path copy = Files.copy(one, root.resolve("copy"));
        list();
        fail(() -> Files.copy(one, copy));
        Files.writeString(one, "longer than the first");
        Files.copy(one, copy, StandardCopyOption.REPLACE_EXISTING);
        System.out.println(Files.readString(copy) + ", same file: " + Files.isSameFile(one, copy));
        System.out.println("onto itself: " + Files.copy(one, one).getFileName());
        Files.write(one, new byte[3_000_000]);
        Files.copy(one, root.resolve("large"));
        try (FileChannel channel = FileChannel.open(one)) {
            ByteBuffer room = ByteBuffer.allocate(10);
            System.out.println("read at the end: " + channel.read(room, 2_999_995) + ", "
                    + channel.read(room, 3_000_000) + ", " + channel.read(room, 4_000_000) + ", at " + channel.position());
        }
        System.out.println("large: " + Files.size(root.resolve("large")) + ", "
                + Files.mismatch(one, root.resolve("large")));
        fail(() -> Files.copy(root.resolve("none"), root.resolve("other")));
        list();
    }

    private static void moves() throws IOException {
        System.out.println("-- moves");
        Path one = root.resolve("one");
        Files.move(root.resolve("copy"), root.resolve("moved"));
        list();
        fail(() -> Files.move(root.resolve("moved"), one));
        Files.move(root.resolve("moved"), one, StandardCopyOption.REPLACE_EXISTING);
        System.out.println(Files.readString(one));
        Files.move(one, root.resolve("large"), StandardCopyOption.ATOMIC_MOVE);
        System.out.println(Files.readString(root.resolve("large")));
        fail(() -> Files.move(root.resolve("none"), root.resolve("other")));
        list();
    }

    private static void directories() throws IOException {
        System.out.println("-- directories");
        Path directory = Files.createDirectory(root.resolve("directory"));
        Files.move(root.resolve("large"), directory.resolve("inside"));
        Files.copy(directory, root.resolve("empty"));
        Files.move(directory, root.resolve("renamed"));
        list();
        fail(() -> Files.move(root.resolve("empty"), root.resolve("renamed"), StandardCopyOption.REPLACE_EXISTING));
        Files.move(root.resolve("renamed"), root.resolve("empty"), StandardCopyOption.REPLACE_EXISTING);
        list();
        BasicFileAttributes attributes = Files.readAttributes(root.resolve("empty/inside"), BasicFileAttributes.class);
        System.out.println(attributes.isRegularFile() + ", " + attributes.size());
    }

    private interface Action {
        void run() throws IOException;
    }

    private static void fail(Action action) throws IOException {
        try {
            action.run();
            System.out.println("no failure");
        } catch (FileAlreadyExistsException | NoSuchFileException | DirectoryNotEmptyException e) {
            System.out.println(e.getClass().getSimpleName() + " " + Path.of(e.getFile()).getFileName());
        }
    }

    private static void list() throws IOException {
        try (Stream<Path> files = Files.walk(root)) {
            for (Path file : files.sorted().skip(1).toList()) {
                String name = root.relativize(file).toString().replace('\\', '/');
                System.out.println("  " + name + (Files.isDirectory(file) ? "/" : " " + Files.size(file)));
            }
        }
    }
}
