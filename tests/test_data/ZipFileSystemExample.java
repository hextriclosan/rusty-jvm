package samples.zlib.zipfilesystem;

import java.io.IOException;
import java.io.InputStream;
import java.io.OutputStream;
import java.net.URI;
import java.nio.file.FileAlreadyExistsException;
import java.nio.file.FileSystem;
import java.nio.file.FileSystems;
import java.nio.file.Files;
import java.nio.file.NoSuchFileException;
import java.nio.file.Path;
import java.nio.file.ReadOnlyFileSystemException;
import java.nio.file.StandardCopyOption;
import java.util.Collections;
import java.util.Comparator;
import java.util.List;
import java.util.Map;
import java.util.stream.Stream;
import java.util.zip.ZipEntry;
import java.util.zip.ZipFile;

/** A ZIP file as a file system: made, changed, and read again. */
public class ZipFileSystemExample {
    public static void main(String[] args) throws IOException {
        Path directory = Files.createTempDirectory("zip-file-system");
        Path archive = directory.resolve("archive.zip");
        try {
            create(archive);
            change(archive);
            readAsFile(archive);
            readOnly(archive);
        } finally {
            try (Stream<Path> files = Files.walk(directory)) {
                for (Path file : files.sorted(Comparator.reverseOrder()).toList()) {
                    Files.delete(file);
                }
            }
        }
    }

    private static void create(Path archive) throws IOException {
        URI uri = URI.create("jar:" + archive.toUri());
        try (FileSystem zip = FileSystems.newFileSystem(uri, Map.of("create", "true"))) {
            Files.writeString(zip.getPath("/first.txt"), "the first\nof them");
            Files.createDirectories(zip.getPath("/a/b"));
            for (int i = 0; i < 3; i++) {
                Files.writeString(zip.getPath("/a/b/" + i), ("line " + i + "\n").repeat(1000 * i));
            }
            try (OutputStream out = Files.newOutputStream(zip.getPath("/a/bytes"))) {
                for (int i = 0; i < 20_000; i++) {
                    out.write(i * i);
                }
            }
            Files.copy(zip.getPath("/first.txt"), zip.getPath("/a/copy.txt"));
            try {
                Files.copy(zip.getPath("/first.txt"), zip.getPath("/a/copy.txt"));
            } catch (FileAlreadyExistsException e) {
                System.out.println("there: " + e.getMessage());
            }
            System.out.println("open: " + zip.isOpen() + ", read only: " + zip.isReadOnly());
        }
        try (FileSystem zip = FileSystems.newFileSystem(archive)) {
            list(zip);
        }
    }

    private static void change(Path archive) throws IOException {
        try (FileSystem zip = FileSystems.newFileSystem(archive)) {
            Files.delete(zip.getPath("/a/b/1"));
            Files.move(zip.getPath("/a/b/2"), zip.getPath("/moved"));
            Files.copy(zip.getPath("/moved"), zip.getPath("/a/copy.txt"), StandardCopyOption.REPLACE_EXISTING);
            Files.write(zip.getPath("/first.txt"), List.of("another"));
            try {
                Files.readString(zip.getPath("/a/b/1"));
            } catch (NoSuchFileException e) {
                System.out.println("not there: " + e.getMessage());
            }
        }
        try (FileSystem zip = FileSystems.newFileSystem(archive)) {
            list(zip);
            System.out.println(Files.readAllLines(zip.getPath("/moved")).get(1999));
            try (InputStream in = Files.newInputStream(zip.getPath("/a/bytes"))) {
                in.skipNBytes(19_999);
                System.out.println("the last: " + in.read() + ", " + in.read());
            }
        }
    }

    private static void readAsFile(Path archive) throws IOException {
        try (ZipFile file = new ZipFile(archive.toFile())) {
            List<? extends ZipEntry> entries = Collections.list(file.entries());
            System.out.println("entries: " + entries.size());
            for (ZipEntry entry : entries.stream().sorted((a, b) -> a.getName().compareTo(b.getName())).toList()) {
                int length = file.getInputStream(entry).readAllBytes().length;
                System.out.println(entry.getName() + " " + length + " " + Long.toHexString(entry.getCrc()));
            }
        }
    }

    private static void readOnly(Path archive) throws IOException {
        try (FileSystem zip = FileSystems.newFileSystem(archive, Map.of("accessMode", "readOnly"))) {
            Files.writeString(zip.getPath("/first.txt"), "no");
        } catch (ReadOnlyFileSystemException e) {
            System.out.println("read only: " + e.getMessage());
        } catch (UnsupportedOperationException e) {
            System.out.println("not supported: " + e.getMessage());
        }
    }

    private static void list(FileSystem zip) throws IOException {
        try (Stream<Path> paths = Files.walk(zip.getPath("/"))) {
            for (Path path : paths.sorted().toList()) {
                System.out.println(path + (Files.isDirectory(path) ? "" : " " + Files.size(path)));
            }
        }
    }
}
