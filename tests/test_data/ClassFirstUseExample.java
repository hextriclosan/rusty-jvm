package samples.concurrency.firstuse;

import java.lang.reflect.Array;
import java.util.Arrays;
import java.util.TreeSet;
import java.util.concurrent.CyclicBarrier;
import java.util.concurrent.atomic.AtomicInteger;

/**
 * Eight threads use a class for the first time at the same moment, class after class: an
 * instance of it, its {@code Class}, a static field of it and an array of arrays of it, in a
 * different order from class to class. Then they make arrays of a type none made before, type
 * after type, by reflection. Whichever thread comes first, a class is one for all of them: one
 * {@code Class}, one set of static fields, initialized one time.
 */
public class ClassFirstUseExample {
    static final int THREADS = 8;
    static final int CLASSES = 12;
    static final int DEPTH = 60;
    static final AtomicInteger INITIALIZED = new AtomicInteger();

    static Object token() {
        INITIALIZED.incrementAndGet();
        return new Object();
    }

    static class C0 {
        static final Object TOKEN = token();
    }

    static class C1 {
        static final Object TOKEN = token();
    }

    static class C2 {
        static final Object TOKEN = token();
    }

    static class C3 {
        static final Object TOKEN = token();
    }

    static class C4 {
        static final Object TOKEN = token();
    }

    static class C5 {
        static final Object TOKEN = token();
    }

    static class C6 {
        static final Object TOKEN = token();
    }

    static class C7 {
        static final Object TOKEN = token();
    }

    static class C8 {
        static final Object TOKEN = token();
    }

    static class C9 {
        static final Object TOKEN = token();
    }

    static class C10 {
        static final Object TOKEN = token();
    }

    static class C11 {
        static final Object TOKEN = token();
    }

    static class Leaf {
    }

    /** An instance of the class, its {@code Class}, its token and an array of arrays of it. */
    static Object[] use(int which) {
        Object[] used = new Object[4];
        switch (which) {
            case 0:
                used[0] = new C0();
                used[1] = C0.class;
                used[2] = C0.TOKEN;
                used[3] = new C0[1][1];
                break;
            case 1:
                used[1] = C1.class;
                used[3] = new C1[1][1];
                used[0] = new C1();
                used[2] = C1.TOKEN;
                break;
            case 2:
                used[3] = new C2[1][1];
                used[2] = C2.TOKEN;
                used[1] = C2.class;
                used[0] = new C2();
                break;
            case 3:
                used[2] = C3.TOKEN;
                used[0] = new C3();
                used[3] = new C3[1][1];
                used[1] = C3.class;
                break;
            case 4:
                used[0] = new C4();
                used[1] = C4.class;
                used[2] = C4.TOKEN;
                used[3] = new C4[1][1];
                break;
            case 5:
                used[1] = C5.class;
                used[3] = new C5[1][1];
                used[0] = new C5();
                used[2] = C5.TOKEN;
                break;
            case 6:
                used[3] = new C6[1][1];
                used[2] = C6.TOKEN;
                used[1] = C6.class;
                used[0] = new C6();
                break;
            case 7:
                used[2] = C7.TOKEN;
                used[0] = new C7();
                used[3] = new C7[1][1];
                used[1] = C7.class;
                break;
            case 8:
                used[0] = new C8();
                used[1] = C8.class;
                used[2] = C8.TOKEN;
                used[3] = new C8[1][1];
                break;
            case 9:
                used[1] = C9.class;
                used[3] = new C9[1][1];
                used[0] = new C9();
                used[2] = C9.TOKEN;
                break;
            case 10:
                used[3] = new C10[1][1];
                used[2] = C10.TOKEN;
                used[1] = C10.class;
                used[0] = new C10();
                break;
            case 11:
                used[2] = C11.TOKEN;
                used[0] = new C11();
                used[3] = new C11[1][1];
                used[1] = C11.class;
                break;
            default:
                throw new IllegalArgumentException("no class " + which);
        }
        return used;
    }

    /** The token of the class again, by an instruction no thread ran. */
    static Object tokenOf(int which) {
        switch (which) {
            case 0: return C0.TOKEN;
            case 1: return C1.TOKEN;
            case 2: return C2.TOKEN;
            case 3: return C3.TOKEN;
            case 4: return C4.TOKEN;
            case 5: return C5.TOKEN;
            case 6: return C6.TOKEN;
            case 7: return C7.TOKEN;
            case 8: return C8.TOKEN;
            case 9: return C9.TOKEN;
            case 10: return C10.TOKEN;
            case 11: return C11.TOKEN;
            default: throw new IllegalArgumentException("no class " + which);
        }
    }

    interface Round {
        void run(int thread, int round) throws Exception;
    }

    /** Has eight threads run each round at the same moment, and tells what failed in them. */
    static TreeSet<String> atOnce(int rounds, Round what) throws Exception {
        CyclicBarrier together = new CyclicBarrier(THREADS);
        TreeSet<String> failed = new TreeSet<>();
        Thread[] threads = new Thread[THREADS];
        for (int number = 0; number < THREADS; number++) {
            int thread = number;
            threads[number] = new Thread(() -> {
                try {
                    for (int round = 0; round < rounds; round++) {
                        together.await();
                        what.run(thread, round);
                    }
                } catch (Throwable e) {
                    synchronized (failed) {
                        failed.add(e.toString());
                    }
                    // the others do not wait for a thread that is gone
                    together.reset();
                }
            });
            threads[number].start();
        }
        for (Thread thread : threads) {
            thread.join();
        }
        return failed;
    }

    public static void main(String[] args) throws Exception {
        classes();
        arrays();
    }

    static void classes() throws Exception {
        Object[][][] used = new Object[THREADS][CLASSES][];
        TreeSet<String> failed = atOnce(CLASSES, (thread, round) -> used[thread][round] = use(round));

        boolean same = true;
        boolean ofOneClass = true;
        boolean rightOnes = true;
        for (int which = 0; which < CLASSES && failed.isEmpty(); which++) {
            Object[] first = used[0][which];
            Class<?> type = (Class<?>) first[1];
            for (int thread = 0; thread < THREADS; thread++) {
                Object[] mine = used[thread][which];
                same &= mine[0].getClass() == type
                        && mine[1] == type
                        && mine[2] == first[2]
                        && mine[3].getClass() == first[3].getClass();
            }
            ofOneClass &= tokenOf(which) == first[2];
            Class<?> arrays = first[3].getClass();
            rightOnes &= type.getName().equals(ClassFirstUseExample.class.getName() + "$C" + which)
                    && arrays.getName().equals("[[L" + type.getName() + ";")
                    && arrays.getComponentType().getComponentType() == type
                    && ((Object[][]) first[3])[0].getClass() == arrays.getComponentType();
        }
        System.out.println("twelve classes, each first used by eight threads at once: failed "
                + failed + ", the same for every thread " + same + ", the right ones " + rightOnes);
        System.out.println("a class has one set of static fields: " + ofOneClass
                + ", initialized " + INITIALIZED.get() + " times");
    }

    static void arrays() throws Exception {
        Class<?>[] elements = {int.class, String.class, Leaf.class};
        Class<?>[][] made = new Class<?>[THREADS][elements.length * DEPTH];
        TreeSet<String> failed = atOnce(elements.length * DEPTH, (thread, round) -> {
            // arrays of the type of the round before, which the thread found by itself
            Class<?> of = round % DEPTH == 0 ? elements[round / DEPTH] : made[thread][round - 1];
            made[thread][round] = Array.newInstance(of, 1).getClass();
        });

        boolean same = true;
        boolean ofTheOneBefore = true;
        String[] last = new String[elements.length];
        for (int round = 0; round < elements.length * DEPTH && failed.isEmpty(); round++) {
            Class<?> type = made[0][round];
            for (int thread = 0; thread < THREADS; thread++) {
                same &= made[thread][round] == type;
            }
            Class<?> of = round % DEPTH == 0 ? elements[round / DEPTH] : made[0][round - 1];
            ofTheOneBefore &= type.getComponentType() == of;
            if (round % DEPTH == DEPTH - 1) {
                String name = type.getName();
                int dimensions = name.lastIndexOf('[') + 1;
                last[round / DEPTH] = dimensions + " of " + name.substring(dimensions);
            }
        }
        System.out.println("one hundred and eighty types of arrays, each first made by eight"
                + " threads at once: failed " + failed + ", the same for every thread " + same);
        System.out.println("each is of arrays of the one before: " + ofTheOneBefore
                + ", the last ones " + Arrays.toString(last));
    }
}
