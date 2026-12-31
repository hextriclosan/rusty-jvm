package samples.io.serialization;

import java.io.ByteArrayInputStream;
import java.io.ByteArrayOutputStream;
import java.io.IOException;
import java.io.InvalidObjectException;
import java.io.NotSerializableException;
import java.io.ObjectInputStream;
import java.io.ObjectOutputStream;
import java.io.ObjectStreamClass;
import java.io.Serializable;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.HashMap;
import java.util.List;
import java.util.Map;
import java.util.TreeMap;

/** Writes objects to bytes and reads them again, as remote calls do with their arguments. */
public class SerializationExample {
    /** Its constructor runs when an object of a subclass is read: it is not serializable. */
    static class Base {
        String made = "by the constructor";
        int kept = 1;

        Base() {
            System.out.println("a base is made");
        }
    }

    static class Person extends Base implements Serializable {
        private static final long serialVersionUID = 7;
        final String name;
        transient int age;
        Person friend;

        Person(String name, int age) {
            this.name = name;
            this.age = age;
            this.kept = 5;
            System.out.println("a person is made");
        }

        @Override
        public String toString() {
            return name + " " + age + " " + kept + " " + made + ", friend: "
                    + (friend == null ? null : friend.name);
        }
    }

    /** Writes more than its fields, and checks what it reads. */
    static class Account implements Serializable {
        private static final long serialVersionUID = 1;
        private transient long cents;

        Account(long cents) {
            this.cents = cents;
        }

        private void writeObject(ObjectOutputStream out) throws IOException {
            out.defaultWriteObject();
            out.writeLong(cents);
        }

        private void readObject(ObjectInputStream in) throws IOException, ClassNotFoundException {
            in.defaultReadObject();
            cents = in.readLong();
            if (cents < 0) {
                throw new InvalidObjectException("less than nothing: " + cents);
            }
        }
    }

    enum Level { LOW, HIGH }

    record Point(int x, double y, Level level) implements Serializable {
        Point {
            System.out.println("a point is made of " + x);
        }
    }

    static class Only implements Serializable {
        private static final long serialVersionUID = 1;
        static final Only ONE = new Only();

        private Object readResolve() {
            return ONE;
        }
    }

    static class WithInitializer implements Serializable {
        static final List<String> LOG = new ArrayList<>();
        int number;
    }

    public static void main(String[] args) throws Exception {
        System.out.println("-- objects");
        Person ada = new Person("Ada", 36);
        ada.friend = new Person("Bob", 40);
        ada.friend.friend = ada;
        Person read = copy(ada);
        System.out.println(read + ", the same friend: " + (read.friend.friend == read));

        System.out.println("-- what a class does by itself");
        System.out.println(copy(new Account(250)).cents);
        try {
            copy(new Account(-3));
        } catch (InvalidObjectException e) {
            System.out.println(e.getMessage());
        }
        System.out.println("one: " + (copy(Only.ONE) == Only.ONE));

        System.out.println("-- values of the language");
        System.out.println(copy(new Point(3, 2.5, Level.HIGH)));
        System.out.println("the same constant: " + (copy(Level.LOW) == Level.LOW));
        System.out.println(Arrays.deepToString(copy(new Object[] {1, 2L, 'c', "text", new int[] {4, 5}, null})));

        System.out.println("-- collections");
        Map<String, List<Integer>> map = new TreeMap<>(Map.of("a", List.of(1, 2), "b", List.of()));
        System.out.println(copy(map) + " " + copy(map).getClass().getName());
        System.out.println(copy(new HashMap<>(Map.of("key", 1.5f))));

        System.out.println("-- classes");
        System.out.println(copy(Person.class) == Person.class);
        System.out.println(ObjectStreamClass.lookup(Person.class));
        // it has no version of its own: it is told from its members, a static initializer among them
        System.out.println(ObjectStreamClass.lookup(WithInitializer.class).getSerialVersionUID());

        System.out.println("-- what is not serializable");
        try {
            copy(new Object[] {new Base()});
        } catch (NotSerializableException e) {
            System.out.println(e.getMessage());
        }
    }

    @SuppressWarnings("unchecked")
    private static <T> T copy(T object) throws IOException, ClassNotFoundException {
        ByteArrayOutputStream bytes = new ByteArrayOutputStream();
        try (ObjectOutputStream out = new ObjectOutputStream(bytes)) {
            out.writeObject(object);
        }
        try (ObjectInputStream in = new ObjectInputStream(new ByteArrayInputStream(bytes.toByteArray()))) {
            return (T) in.readObject();
        }
    }
}
