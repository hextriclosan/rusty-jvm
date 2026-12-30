package samples.nio.moveandlinkfiles;

import java.io.IOException;
import java.nio.file.FileAlreadyExistsException;
import java.nio.file.Files;
import java.nio.file.NoSuchFileException;
import java.nio.file.NotLinkException;
import java.nio.file.Path;
import java.nio.file.StandardCopyOption;

/**
 * A file gets another name, one more name, and a symbolic link that names it, as
 * `java.nio.file.Files` does that with `move`, `createLink` and `createSymbolicLink`.
 */
public class MoveAndLinkFilesExample {
    public static void main(String[] args) throws IOException {
        Path root = Files.createDirectory(Path.of(args[0]));
        Path first = Files.writeString(root.resolve("first.txt"), "first");
        Path other = Files.writeString(root.resolve("other.txt"), "other");

        // another name in the same directory
        Path moved = Files.move(first, root.resolve("moved.txt"));
        System.out.println("moved: " + Files.exists(first) + " " + Files.readString(moved));
        // a name that is taken
        try {
            Files.move(moved, other);
            System.out.println("moved onto a file");
        } catch (FileAlreadyExistsException e) {
            System.out.println("the name is taken: " + shown(root, e.getFile()));
        }
        Files.move(moved, other, StandardCopyOption.REPLACE_EXISTING);
        System.out.println("in place of it: " + Files.exists(moved) + " " + Files.readString(other));
        // in one step, as a program does that puts a new file in place of an old one
        Path fresh = Files.writeString(root.resolve("fresh.tmp"), "fresh");
        Files.move(fresh, other, StandardCopyOption.ATOMIC_MOVE);
        System.out.println("in one step: " + Files.exists(fresh) + " " + Files.readString(other));
        // a directory with what is in it
        Path inner = Files.createDirectory(root.resolve("inner"));
        Files.writeString(inner.resolve("leaf.txt"), "leaf");
        Path renamed = Files.move(inner, root.resolve("renamed"));
        System.out.println("a directory: " + Files.exists(inner) + " " + Files.readString(renamed.resolve("leaf.txt")));
        // what is not there
        try {
            Files.move(root.resolve("missing.txt"), root.resolve("nowhere.txt"));
            System.out.println("moved nothing");
        } catch (NoSuchFileException e) {
            System.out.println("nothing to move: " + shown(root, e.getFile()));
        }

        // one more name of the same file
        Path twin = Files.createLink(root.resolve("twin.txt"), other);
        Files.writeString(other, "both");
        System.out.println("a link: " + Files.readString(twin) + " " + Files.isSameFile(twin, other)
                + " " + Files.isSymbolicLink(twin));
        try {
            Files.createLink(twin, other);
            System.out.println("linked onto a file");
        } catch (FileAlreadyExistsException e) {
            System.out.println("the name of the link is taken: " + shown(root, e.getFile()));
        }
        Files.delete(other);
        System.out.println("without the first name: " + Files.readString(twin));

        // a symbolic link, to a file by a path from its own directory and to a directory
        Path pointer = Files.createSymbolicLink(root.resolve("pointer"), Path.of("twin.txt"));
        System.out.println("a symbolic link: " + Files.isSymbolicLink(pointer) + " names "
                + Files.readSymbolicLink(pointer) + " and reads " + Files.readString(pointer));
        Path door = Files.createSymbolicLink(root.resolve("door"), renamed);
        System.out.println("to a directory: " + Files.isDirectory(door) + " "
                + Files.readString(door.resolve("leaf.txt")) + " "
                + Files.readSymbolicLink(door).equals(renamed));
        // one that names nothing is a link all the same
        Path dangling = Files.createSymbolicLink(root.resolve("dangling"), Path.of("gone"));
        System.out.println("names nothing: " + Files.isSymbolicLink(dangling) + " " + Files.exists(dangling)
                + " " + Files.readSymbolicLink(dangling));
        try {
            Files.readSymbolicLink(twin);
            System.out.println("a file names something");
        } catch (NotLinkException e) {
            System.out.println("no link: " + shown(root, e.getFile()));
        }
        // the link moves, and what it names stays
        Path movedPointer = Files.move(pointer, root.resolve("moved-pointer"));
        System.out.println("the link moved: " + Files.isSymbolicLink(movedPointer) + " "
                + Files.readSymbolicLink(movedPointer) + " " + Files.exists(twin));

        for (Path path : new Path[] {movedPointer, door, dangling, twin, renamed.resolve("leaf.txt"), renamed, root}) {
            Files.delete(path);
        }
        System.out.println("all of it is there: " + Files.exists(root));
    }

    private static String shown(Path root, String file) {
        return root.relativize(Path.of(file)).toString();
    }
}
