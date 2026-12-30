package samples.io.filestores;

import java.io.IOException;
import java.nio.file.FileStore;
import java.nio.file.FileSystems;
import java.nio.file.Files;
import java.nio.file.NoSuchFileException;
import java.nio.file.Path;
import java.nio.file.attribute.BasicFileAttributeView;
import java.nio.file.attribute.BasicFileAttributes;
import java.nio.file.attribute.DosFileAttributeView;
import java.nio.file.attribute.FileOwnerAttributeView;
import java.nio.file.attribute.PosixFileAttributeView;
import java.util.ArrayList;
import java.util.List;

/**
 * The file systems of the machine: the one of a file, all of them, and their space.
 */
public class FileStoresExample {
    public static void main(String[] args) throws IOException {
        Path here = Path.of(".").toRealPath();

        storeOfAFile(here);
        space(here);
        attributes(here);
        views(here);
        allStores();
        keyOfAFile(here);
        missingFile(here);
    }

    private static void storeOfAFile(Path here) throws IOException {
        System.out.println("-- the store of a file");
        FileStore store = Files.getFileStore(here);
        System.out.println(store);
        System.out.println(store.name() + ", " + store.type() + ", read only: " + store.isReadOnly());

        FileStore same = Files.getFileStore(here.getParent());
        System.out.println("equal: " + store.equals(same) + ", " + (store.hashCode() == same.hashCode()));
        System.out.println("root: " + Files.getFileStore(here.getRoot()));
    }

    private static void space(Path here) throws IOException {
        System.out.println("-- its space");
        FileStore store = Files.getFileStore(here);
        long total = store.getTotalSpace();
        System.out.println("total: " + total + ", as the file has it: " + (total == here.toFile().getTotalSpace()));
        System.out.println("block: " + store.getBlockSize());
        // other programs write to the disk too
        long usable = store.getUsableSpace();
        long unallocated = store.getUnallocatedSpace();
        System.out.println("usable: " + (usable > 0 && usable <= total));
        System.out.println("unallocated: " + (unallocated > 0 && unallocated <= total));
    }

    private static void attributes(Path here) throws IOException {
        System.out.println("-- its attributes");
        FileStore store = Files.getFileStore(here);
        System.out.println("totalSpace: " + store.getAttribute("totalSpace").equals(store.getTotalSpace()));
        System.out.println("usableSpace: " + ((long) store.getAttribute("usableSpace") > 0));
        try {
            store.getAttribute("colour");
        } catch (UnsupportedOperationException e) {
            System.out.println(e.getMessage());
        }
    }

    private static void views(Path here) throws IOException {
        System.out.println("-- the attributes of its files");
        FileStore store = Files.getFileStore(here);
        System.out.println("basic: " + store.supportsFileAttributeView(BasicFileAttributeView.class));
        System.out.println("owner: " + store.supportsFileAttributeView(FileOwnerAttributeView.class));
        System.out.println("posix: " + store.supportsFileAttributeView(PosixFileAttributeView.class));
        System.out.println("dos: " + store.supportsFileAttributeView(DosFileAttributeView.class));
        for (String name : List.of("basic", "posix", "unix", "acl", "colour")) {
            System.out.println(name + ": " + store.supportsFileAttributeView(name));
        }
    }

    private static void allStores() throws IOException {
        System.out.println("-- all stores");
        FileStore store = Files.getFileStore(Path.of("").toAbsolutePath());
        List<String> types = new ArrayList<>();
        boolean found = false;
        for (FileStore each : FileSystems.getDefault().getFileStores()) {
            types.add(each.type());
            found |= each.type().equals(store.type()) && each.name().equals(store.name());
        }
        System.out.println("some: " + !types.isEmpty() + ", the one of this directory: " + found);
        System.out.println("each has a type: " + types.stream().noneMatch(String::isEmpty));
    }

    private static void keyOfAFile(Path here) throws IOException {
        System.out.println("-- the key of a file: its device and its number there");
        System.out.println(Files.readAttributes(here, BasicFileAttributes.class).fileKey());
        System.out.println(Files.readAttributes(here.getRoot(), BasicFileAttributes.class).fileKey());
    }

    private static void missingFile(Path here) throws IOException {
        System.out.println("-- a file that is not there");
        try {
            Files.getFileStore(here.resolve("nowhere"));
        } catch (NoSuchFileException e) {
            System.out.println("NoSuchFileException: " + here.relativize(Path.of(e.getFile())));
        }
    }
}
