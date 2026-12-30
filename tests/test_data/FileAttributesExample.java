package samples.nio.fileattributes;

import java.io.IOException;
import java.nio.ByteBuffer;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.LinkOption;
import java.nio.file.NoSuchFileException;
import java.nio.file.Path;
import java.nio.file.attribute.BasicFileAttributeView;
import java.nio.file.attribute.BasicFileAttributes;
import java.nio.file.attribute.FileTime;
import java.nio.file.attribute.GroupPrincipal;
import java.nio.file.attribute.PosixFileAttributeView;
import java.nio.file.attribute.PosixFileAttributes;
import java.nio.file.attribute.PosixFilePermissions;
import java.nio.file.attribute.UserDefinedFileAttributeView;
import java.nio.file.attribute.UserPrincipal;
import java.nio.file.attribute.UserPrincipalLookupService;
import java.nio.file.attribute.UserPrincipalNotFoundException;
import java.time.Instant;
import java.util.List;
import java.util.TreeSet;

/**
 * What the system knows about a file, beside its content: who can use it, who owns it, its times,
 * the attributes that a program gives it, and the type of its content.
 */
public class FileAttributesExample {
    public static void main(String[] args) throws IOException {
        Path root = Path.of(args[0]);
        permissions(root);
        owner(root);
        times(root);
        timesOfALink(root);
        userDefined(root);
        contentType(root);
        names(root);
    }

    private static void permissions(Path root) throws IOException {
        System.out.println("-- permissions");
        Path file = Files.writeString(root.resolve("permissions.txt"), "text");
        for (String text : List.of("rw-r-----", "rwxr-xr-x", "r--------")) {
            Files.setPosixFilePermissions(file, PosixFilePermissions.fromString(text));
            String now = PosixFilePermissions.toString(Files.getPosixFilePermissions(file));
            System.out.println(now + ", execute: " + Files.isExecutable(file));
        }
        Files.setAttribute(file, "unix:mode", 0640);
        System.out.println("mode: " + Integer.toOctalString((int) Files.getAttribute(file, "unix:mode")));

        var atBirth = PosixFilePermissions.asFileAttribute(PosixFilePermissions.fromString("rwx------"));
        Path directory = Files.createDirectory(root.resolve("private"), atBirth);
        System.out.println(PosixFilePermissions.toString(Files.getPosixFilePermissions(directory)));
        try {
            Files.setPosixFilePermissions(root.resolve("nowhere"), PosixFilePermissions.fromString("rw-------"));
        } catch (NoSuchFileException e) {
            System.out.println("NoSuchFileException: " + root.relativize(Path.of(e.getFile())));
        }
    }

    private static void owner(Path root) throws IOException {
        System.out.println("-- the owner");
        Path file = Files.writeString(root.resolve("owner.txt"), "text");
        UserPrincipal owner = Files.getOwner(file);
        System.out.println(owner + ", this user: " + owner.getName().equals(System.getProperty("user.name")));
        PosixFileAttributes attributes = Files.readAttributes(file, PosixFileAttributes.class);
        GroupPrincipal group = attributes.group();
        System.out.println("group: " + group + ", same owner: " + attributes.owner().equals(owner));

        // what the file has already, which each user can set
        Files.setOwner(file, owner);
        Files.getFileAttributeView(file, PosixFileAttributeView.class).setGroup(group);
        Path link = Files.createSymbolicLink(root.resolve("link of owner"), file);
        Files.getFileAttributeView(link, PosixFileAttributeView.class, LinkOption.NOFOLLOW_LINKS).setGroup(group);
        System.out.println("now: " + Files.getOwner(file).equals(owner));

        UserPrincipalLookupService service = root.getFileSystem().getUserPrincipalLookupService();
        UserPrincipal superUser = service.lookupPrincipalByName("root");
        System.out.println(superUser + ", " + superUser.equals(owner));
        System.out.println(service.lookupPrincipalByGroupName(group.getName()).equals(group));
        try {
            service.lookupPrincipalByName("nobody of this name");
        } catch (UserPrincipalNotFoundException e) {
            System.out.println("not found: " + e.getName());
        }
        try {
            service.lookupPrincipalByGroupName("no group of this name");
        } catch (UserPrincipalNotFoundException e) {
            System.out.println("not found: " + e.getName());
        }
    }

    private static void times(Path root) throws IOException {
        System.out.println("-- times");
        Path file = Files.writeString(root.resolve("times.txt"), "text");
        FileTime now = FileTime.from(Instant.now());
        BasicFileAttributes attributes = Files.readAttributes(file, BasicFileAttributes.class);
        long age = now.toMillis() - attributes.creationTime().toMillis();
        System.out.println("made just now: " + (age > -60_000 && age < 60_000));

        FileTime modification = FileTime.from(Instant.parse("2020-02-03T04:05:06.123456Z"));
        System.out.println(Files.getLastModifiedTime(Files.setLastModifiedTime(file, modification)));

        BasicFileAttributeView view = Files.getFileAttributeView(file, BasicFileAttributeView.class);
        FileTime access = FileTime.from(Instant.parse("2021-01-01T00:00:00.5Z"));
        FileTime creation = FileTime.from(Instant.parse("2019-01-01T00:00:00Z"));
        view.setTimes(modification, access, creation);
        attributes = view.readAttributes();
        System.out.println(attributes.lastModifiedTime() + ", " + attributes.lastAccessTime());
        // macOS can set the time when a file was made, Linux cannot
        System.out.println("creation set: " + attributes.creationTime().equals(creation));

        view.setTimes(null, FileTime.fromMillis(1_000), null);
        attributes = view.readAttributes();
        System.out.println(attributes.lastModifiedTime() + ", " + attributes.lastAccessTime());
        view.setTimes(FileTime.from(Instant.parse("1965-01-01T00:00:00Z")), null, null);
        System.out.println(Files.getLastModifiedTime(file));
        System.out.println(new TreeSet<>(Files.readAttributes(file, "posix:*").keySet()));
        System.out.println(new TreeSet<>(Files.readAttributes(file, "unix:*").keySet()));
    }

    private static void timesOfALink(Path root) throws IOException {
        System.out.println("-- times of a link");
        Path file = Files.writeString(root.resolve("target.txt"), "text");
        Path link = Files.createSymbolicLink(root.resolve("link"), Path.of("target.txt"));
        Files.setLastModifiedTime(file, FileTime.fromMillis(5_000));
        Files.getFileAttributeView(link, BasicFileAttributeView.class, LinkOption.NOFOLLOW_LINKS)
                .setTimes(FileTime.fromMillis(9_000), null, null);
        System.out.println("link: " + Files.getLastModifiedTime(link, LinkOption.NOFOLLOW_LINKS));
        System.out.println("target: " + Files.getLastModifiedTime(link));
    }

    private static void userDefined(Path root) throws IOException {
        System.out.println("-- attributes of the program");
        Path file = Files.writeString(root.resolve("defined.txt"), "text");
        UserDefinedFileAttributeView view = Files.getFileAttributeView(file, UserDefinedFileAttributeView.class);
        System.out.println(view.name() + ": " + view.list());
        view.write("author", StandardCharsets.UTF_8.encode("Jörg"));
        ByteBuffer direct = ByteBuffer.allocateDirect(3);
        direct.put(new byte[] {1, 2, 3}).flip();
        view.write("bytes", direct);
        view.write("empty", ByteBuffer.allocate(0));
        System.out.println(new TreeSet<>(view.list()));
        System.out.println(view.size("author") + ", " + view.size("bytes") + ", " + view.size("empty"));

        ByteBuffer value = ByteBuffer.allocate(16);
        System.out.println(view.read("author", value) + ": " + StandardCharsets.UTF_8.decode(value.flip()));
        System.out.println(((byte[]) Files.getAttribute(file, "user:bytes")).length);
        try {
            view.read("author", ByteBuffer.allocate(2));
        } catch (IOException e) {
            System.out.println(e.getMessage().replace(root.toString(), ""));
        }
        view.delete("bytes");
        System.out.println(new TreeSet<>(view.list()));
        try {
            view.size("bytes");
        } catch (IOException e) {
            System.out.println(e.getMessage().replace(root.toString(), ""));
        }
    }

    private static void contentType(Path root) throws IOException {
        System.out.println("-- the type of the content");
        for (String name : List.of("page.html", "image.png", "data.json", "letter", "file.of-no-program")) {
            System.out.println(name + ": " + Files.probeContentType(root.resolve(name)));
        }
    }

    private static void names(Path root) throws IOException {
        System.out.println("-- names with other letters");
        Path directory = Files.createDirectory(root.resolve("über"));
        for (String name : List.of("café", "café", "日本", "😀")) {
            Path file = Files.writeString(directory.resolve(name), name);
            System.out.println(file.getFileName() + ": " + name.length() + ", " + Files.readString(file).length());
        }
        try (var files = Files.list(directory)) {
            files.map(file -> file.getFileName().toString()).sorted()
                    .forEach(name -> System.out.println(name + ", " + name.length()));
        }
        System.out.println(directory.toRealPath().getFileName().toString().length());
    }
}
