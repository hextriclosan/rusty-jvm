package samples.nio.filecopy;

import java.io.ByteArrayInputStream;
import java.io.ByteArrayOutputStream;
import java.io.IOException;
import java.nio.ByteBuffer;
import java.nio.channels.SeekableByteChannel;
import java.nio.file.DirectoryNotEmptyException;
import java.nio.file.DirectoryStream;
import java.nio.file.FileAlreadyExistsException;
import java.nio.file.Files;
import java.nio.file.LinkOption;
import java.nio.file.NoSuchFileException;
import java.nio.file.Path;
import java.nio.file.SecureDirectoryStream;
import java.nio.file.StandardCopyOption;
import java.nio.file.StandardOpenOption;
import java.nio.file.attribute.BasicFileAttributeView;
import java.nio.file.attribute.FileTime;
import java.nio.file.attribute.PosixFileAttributeView;
import java.nio.file.attribute.PosixFilePermissions;
import java.nio.file.attribute.UserDefinedFileAttributeView;
import java.util.Arrays;
import java.util.Set;
import java.util.TreeSet;

/**
 * `Files.copy` copies a file, an empty directory and a symbolic link, with their attributes if the
 * program asks for them. An open directory gives its files whatever name it has.
 */
public class FileCopyExample {
    public static void main(String[] args) throws IOException {
        Path root = Path.of(args[0]);
        content(root);
        options(root);
        attributes(root);
        directoriesAndLinks(root);
        streams(root);
        openDirectory(root);
    }

    private static void content(Path root) throws IOException {
        System.out.println("-- the content");
        byte[] content = new byte[300_001];
        for (int i = 0; i < content.length; i++) {
            content[i] = (byte) (i % 251);
        }
        Path large = Files.write(root.resolve("large.bin"), content);
        Path copy = Files.copy(large, root.resolve("copy.bin"));
        System.out.println(copy.getFileName() + ": " + Arrays.equals(content, Files.readAllBytes(copy)));
        System.out.println("same: " + Files.mismatch(large, copy) + ", " + Files.isSameFile(large, copy));

        // the copy is a file of its own
        Files.writeString(copy, "more", StandardOpenOption.APPEND);
        System.out.println(Files.size(large) + ", " + Files.size(copy) + ", " + Files.mismatch(large, copy));

        Path empty = Files.createFile(root.resolve("empty"));
        System.out.println("empty: " + Files.size(Files.copy(empty, root.resolve("empty too"))));
    }

    private static void options(Path root) throws IOException {
        System.out.println("-- a name that is taken");
        Path first = Files.writeString(root.resolve("first.txt"), "first");
        Path second = Files.writeString(root.resolve("second.txt"), "second");
        try {
            Files.copy(first, second);
        } catch (FileAlreadyExistsException e) {
            System.out.println("FileAlreadyExistsException: " + shown(root, e.getFile()));
        }
        Files.copy(first, second, StandardCopyOption.REPLACE_EXISTING);
        System.out.println(Files.readString(second));
        System.out.println("onto itself: " + Files.readString(Files.copy(first, first)));
        try {
            Files.copy(root.resolve("nowhere"), root.resolve("copy"));
        } catch (NoSuchFileException e) {
            System.out.println("NoSuchFileException: " + shown(root, e.getFile()));
        }
        try {
            Files.copy(first, root.resolve("nowhere").resolve("copy"));
        } catch (NoSuchFileException e) {
            System.out.println("NoSuchFileException: " + shown(root, e.getFile()));
        }
        try {
            Files.copy(first, root.resolve("other"), StandardCopyOption.ATOMIC_MOVE);
        } catch (UnsupportedOperationException e) {
            System.out.println("UnsupportedOperationException: " + e.getMessage());
        }
    }

    private static void attributes(Path root) throws IOException {
        System.out.println("-- the attributes");
        Path file = Files.writeString(root.resolve("attributes.txt"), "text");
        Files.getFileAttributeView(file, UserDefinedFileAttributeView.class)
                .write("author", ByteBuffer.wrap(new byte[] {1, 2}));
        Files.getFileAttributeView(file, BasicFileAttributeView.class)
                .setTimes(FileTime.fromMillis(1_500), FileTime.fromMillis(2_500), null);
        Files.setPosixFilePermissions(file, PosixFilePermissions.fromString("rwxr-x---"));

        Path without = Files.copy(file, root.resolve("without.txt"));
        Path with = Files.copy(file, root.resolve("with.txt"), StandardCopyOption.COPY_ATTRIBUTES);
        for (Path copy : new Path[] {without, with}) {
            System.out.println(copy.getFileName()
                    + ": " + PosixFilePermissions.toString(Files.getPosixFilePermissions(copy))
                    + ", time copied: " + Files.getLastModifiedTime(copy).equals(FileTime.fromMillis(1_500))
                    + ", " + Files.getFileAttributeView(copy, UserDefinedFileAttributeView.class).list()
                    + ", " + Files.readString(copy));
        }
    }

    private static void directoriesAndLinks(Path root) throws IOException {
        System.out.println("-- directories and links");
        Path directory = Files.createDirectory(root.resolve("directory"));
        Path inner = Files.writeString(directory.resolve("inner.txt"), "inner");
        Path copy = Files.copy(directory, root.resolve("directory too"));
        try (DirectoryStream<Path> entries = Files.newDirectoryStream(copy)) {
            System.out.println("directory: " + Files.isDirectory(copy) + ", empty: " + !entries.iterator().hasNext());
        }
        try {
            Files.copy(inner, directory, StandardCopyOption.REPLACE_EXISTING);
        } catch (DirectoryNotEmptyException e) {
            System.out.println("DirectoryNotEmptyException: " + shown(root, e.getFile()));
        }

        Path link = Files.createSymbolicLink(root.resolve("link"), Path.of("directory", "inner.txt"));
        Path target = Files.copy(link, root.resolve("target.txt"));
        System.out.println("target: " + Files.isSymbolicLink(target) + ", " + Files.readString(target));
        Path itself = Files.copy(link, root.resolve("link too"), LinkOption.NOFOLLOW_LINKS);
        System.out.println("link: " + Files.isSymbolicLink(itself) + ", " + Files.readSymbolicLink(itself));
    }

    private static void streams(Path root) throws IOException {
        System.out.println("-- streams");
        Path file = root.resolve("stream.txt");
        System.out.println(Files.copy(new ByteArrayInputStream("a stream".getBytes()), file));
        ByteArrayOutputStream out = new ByteArrayOutputStream();
        System.out.println(Files.copy(file, out) + ": " + out);
    }

    private static void openDirectory(Path root) throws IOException {
        System.out.println("-- an open directory");
        Path directory = Files.createDirectory(root.resolve("open"));
        Files.writeString(directory.resolve("a.txt"), "a");
        Files.createDirectory(directory.resolve("inner"));
        try (DirectoryStream<Path> entries = Files.newDirectoryStream(directory)) {
            if (!(entries instanceof SecureDirectoryStream<Path> stream)) {
                System.out.println("no secure stream");
                return;
            }
            // the directory gets another name, and the stream has it still
            Path renamed = Files.move(directory, root.resolve("renamed"));
            Set<StandardOpenOption> options = Set.of(StandardOpenOption.CREATE_NEW, StandardOpenOption.WRITE);
            try (SeekableByteChannel channel = stream.newByteChannel(Path.of("b.txt"), options)) {
                channel.write(ByteBuffer.wrap("bytes".getBytes()));
            }
            System.out.println(Files.readString(renamed.resolve("b.txt")));

            var view = stream.getFileAttributeView(Path.of("b.txt"), PosixFileAttributeView.class);
            view.setPermissions(PosixFilePermissions.fromString("rw-------"));
            view.setTimes(FileTime.fromMillis(3_000), null, null);
            System.out.println(view.readAttributes().size() + ", " + view.readAttributes().lastModifiedTime()
                    + ", " + PosixFilePermissions.toString(view.readAttributes().permissions()));

            try (SecureDirectoryStream<Path> inner = stream.newDirectoryStream(Path.of("inner"))) {
                stream.move(Path.of("b.txt"), inner, Path.of("c.txt"));
            }
            System.out.println(Files.readString(renamed.resolve("inner").resolve("c.txt")));
            stream.deleteFile(Path.of("a.txt"));
            try {
                stream.deleteDirectory(Path.of("inner"));
            } catch (DirectoryNotEmptyException e) {
                System.out.println("DirectoryNotEmptyException: " + e.getMessage());
            }
            Set<String> names = new TreeSet<>();
            stream.forEach(entry -> names.add(entry.getFileName().toString()));
            System.out.println(names.contains("inner"));
        }
    }

    private static String shown(Path root, String file) {
        return file.replace(root + "/", "");
    }
}
