package samples.jit;

import java.io.IOException;
import java.io.InputStream;
import java.lang.invoke.MethodHandles;

/**
 * Calls on objects of many classes: of a method that all of them inherit, of one that some override,
 * of one that each has its own of, and by an interface that hundreds of classes implement.
 */
public class CallsOnManyClassesExample {
    abstract static class Animal {
        private final int weight;
        int fed;

        Animal(int weight) {
            this.weight = weight;
        }

        /** Nothing overrides it. */
        int weight() {
            return weight;
        }

        final int twice() {
            return weight() * 2;
        }

        /** Some override it. */
        int legs() {
            return 4;
        }

        /** Each has its own. */
        abstract String name();

        /** Too large to be inside its caller, and nothing overrides it. */
        int feed(int amount) {
            int eaten = 0;
            for (int i = 0; i < amount; i++) {
                eaten += weight % 3 + 1;
            }
            fed += eaten;
            return eaten;
        }

        int perLeg(int amount) {
            return amount / legs();
        }
    }

    static class Cow extends Animal {
        Cow() {
            super(500);
        }

        @Override
        String name() {
            return "cow";
        }
    }

    static class Hen extends Animal {
        Hen() {
            super(2);
        }

        @Override
        int legs() {
            return 2;
        }

        @Override
        String name() {
            return "hen";
        }
    }

    static class Snake extends Animal {
        Snake() {
            super(3);
        }

        @Override
        int legs() {
            return 0;
        }

        @Override
        String name() {
            return "snake";
        }
    }

    static class Pig extends Animal {
        Pig() {
            super(90);
        }

        @Override
        String name() {
            return "pig";
        }
    }

    static class Duck extends Hen {
        @Override
        String name() {
            return super.name() + " that swims";
        }
    }

    /** Comes when the loops have their code. */
    static class Centipede extends Animal {
        Centipede() {
            super(1);
        }

        @Override
        int legs() {
            return 100;
        }

        @Override
        int weight() {
            return super.weight() + 10;
        }

        @Override
        String name() {
            return "centipede";
        }
    }

    public interface Numbered {
        int number(int of);
    }

    /** Defined again and again, each time as another class. */
    public static class OneOfMany implements Numbered {
        private int calls;

        @Override
        public int number(int of) {
            calls++;
            return of > 500 ? calls : -calls;
        }
    }

    public static void main(String[] args) throws Exception {
        Animal[] animals = {new Cow(), new Hen(), new Pig(), new Duck(), new Cow(), new Pig()};
        System.out.println(all(animals, 6_000));
        System.out.println(all(animals, 6_000));
        animals[4] = new Centipede();
        System.out.println(all(animals, 6_000));
        try {
            animals[5] = null;
            System.out.println(all(animals, 6));
        } catch (NullPointerException e) {
            System.out.println("null: " + e.getStackTrace()[0].getMethodName());
        }
        try {
            System.out.println(legs(new Animal[] {new Hen(), new Snake()}, 6));
        } catch (ArithmeticException e) {
            System.out.println(e.getMessage() + ": " + e.getStackTrace()[0].getMethodName());
        }
        enums();
        hundreds();
    }

    private static String all(Animal[] animals, int rounds) {
        long weights = 0;
        long names = 0;
        long eaten = 0;
        for (int i = 0; i < rounds; i++) {
            Animal animal = animals[i % animals.length];
            weights += animal.weight() + animal.twice();
            names = names * 31 + animal.name().length();
            eaten += animal.feed(i % 4);
        }
        return weights + " " + names + " " + eaten + " " + animals[1].fed + " " + legs(animals, rounds);
    }

    private static long legs(Animal[] animals, int rounds) {
        long legs = 0;
        for (int i = 0; i < rounds; i++) {
            Animal animal = animals[i % animals.length];
            legs += animal.legs() + animal.perLeg(i);
        }
        return legs;
    }

    private static void enums() {
        Enum<?>[] values = {Thread.State.BLOCKED, java.util.concurrent.TimeUnit.DAYS,
            java.math.RoundingMode.HALF_UP, java.time.DayOfWeek.FRIDAY};
        long sum = 0;
        for (int i = 0; i < 6_000; i++) {
            Enum<?> value = values[i % values.length];
            sum += value.ordinal() * 10 + value.name().length();
        }
        System.out.println("enums: " + sum);
    }

    /** More classes than the VM keeps the numbers of the methods of at one time. */
    private static void hundreds() throws IOException, ReflectiveOperationException {
        byte[] bytes;
        try (InputStream in = CallsOnManyClassesExample.class
                .getResourceAsStream("CallsOnManyClassesExample$OneOfMany.class")) {
            bytes = in.readAllBytes();
        }
        Numbered[] many = new Numbered[600];
        for (int i = 0; i < many.length; i++) {
            Class<?> defined = MethodHandles.lookup().defineHiddenClass(bytes, true).lookupClass();
            many[i] = (Numbered) defined.getDeclaredConstructor().newInstance();
        }
        long sum = 0;
        for (int round = 0; round < 40; round++) {
            for (int i = 0; i < many.length; i++) {
                sum = sum * 7 + many[i].number(i);
            }
        }
        System.out.println("hundreds: " + sum);
    }
}
