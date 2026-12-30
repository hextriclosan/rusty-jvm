package samples.nio.directoryentries;

import java.io.IOException;
import java.nio.file.DirectoryStream;
import java.nio.file.Files;
import java.nio.file.NoSuchFileException;
import java.nio.file.NotDirectoryException;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.Collections;
import java.util.Iterator;
import java.util.List;
import java.util.stream.Stream;

/**
 * The entries of a directory, as `java.nio.file` gives them: by a directory stream, with a
 * pattern and with a filter, as a stream of paths, and by a walk of the tree below it. A
 * system gives the entries in an order of its own, so each list is sorted before it is shown.
 */
public class DirectoryEntriesExample {
    public static void main(String[] args) throws IOException {
        Path root = Path.of(args[0]);
        Files.createDirectory(root);
        for (String name : new String[] {"beta.txt", "alpha.txt", "gamma.dat", ".hidden", "delta with space.txt"}) {
            Files.writeString(root.resolve(name), name);
        }
        Path inner = Files.createDirectory(root.resolve("inner"));
        Files.writeString(inner.resolve("leaf.txt"), "leaf");
        Path empty = Files.createDirectory(inner.resolve("empty"));

        // every entry, without the directory itself and the one above it
        try (DirectoryStream<Path> entries = Files.newDirectoryStream(root)) {
            System.out.println("entries: " + names(root, entries));
        }
        // a pattern, and a filter that asks each entry
        try (DirectoryStream<Path> entries = Files.newDirectoryStream(root, "*.txt")) {
            System.out.println("*.txt: " + names(root, entries));
        }
        try (DirectoryStream<Path> entries = Files.newDirectoryStream(root, Files::isDirectory)) {
            System.out.println("directories: " + names(root, entries));
        }
        // a directory with nothing in it
        try (DirectoryStream<Path> entries = Files.newDirectoryStream(empty)) {
            Iterator<Path> iterator = entries.iterator();
            System.out.println("empty has an entry: " + iterator.hasNext());
        }
        // as a stream
        try (Stream<Path> entries = Files.list(root)) {
            System.out.println("list: " + entries.filter(Files::isRegularFile).count() + " files");
        }
        // the tree below the directory
        try (Stream<Path> tree = Files.walk(root)) {
            List<String> found = new ArrayList<>();
            tree.forEach(path -> found.add(shown(root, path)));
            Collections.sort(found);
            System.out.println("walk: " + found);
        }
        try (Stream<Path> tree = Files.walk(root, 1)) {
            System.out.println("walk, one level: " + tree.count());
        }

        // a stream that is closed gives nothing more
        DirectoryStream<Path> closed = Files.newDirectoryStream(root);
        Iterator<Path> iterator = closed.iterator();
        closed.close();
        System.out.println("closed has an entry: " + iterator.hasNext());

        // what is no directory, and what is not there
        try (DirectoryStream<Path> entries = Files.newDirectoryStream(root.resolve("alpha.txt"))) {
            System.out.println("a file has entries");
        } catch (NotDirectoryException e) {
            System.out.println("a file: " + e.getClass().getSimpleName() + " " + shown(root, Path.of(e.getFile())));
        }
        try (DirectoryStream<Path> entries = Files.newDirectoryStream(root.resolve("missing"))) {
            System.out.println("a missing directory has entries");
        } catch (NoSuchFileException e) {
            System.out.println("nothing there: " + e.getClass().getSimpleName() + " " + shown(root, Path.of(e.getFile())));
        }

        // the entries are the way to take a tree away: the deepest first
        try (Stream<Path> tree = Files.walk(root)) {
            List<Path> all = new ArrayList<>();
            tree.forEach(all::add);
            Collections.sort(all, Collections.reverseOrder());
            for (Path path : all) {
                Files.delete(path);
            }
        }
        System.out.println("the directory is there: " + Files.exists(root));
    }

    private static List<String> names(Path root, DirectoryStream<Path> entries) {
        List<String> names = new ArrayList<>();
        for (Path entry : entries) {
            names.add(shown(root, entry));
        }
        Collections.sort(names);
        return names;
    }

    private static String shown(Path root, Path path) {
        String relative = root.relativize(path).toString();
        return relative.isEmpty() ? "." : relative.replace('\\', '/');
    }
}
