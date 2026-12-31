package samples.javacore.lang.identityhashcode;

import java.util.HashSet;
import java.util.IdentityHashMap;
import java.util.Map;
import java.util.Set;

/** The hash code that an object has by itself: a program may take it for a place in an array. */
public class IdentityHashCodeExample {
    static class Overrides {
        @Override
        public int hashCode() {
            return -5;
        }
    }

    public static void main(String[] args) {
        System.out.println("null: " + System.identityHashCode(null));

        Object[] objects = new Object[20_000];
        int[] table = new int[16];
        int notAboveZero = 0;
        Set<Integer> hashCodes = new HashSet<>();
        for (int i = 0; i < objects.length; i++) {
            objects[i] = i % 2 == 0 ? new Object() : new int[1];
            int hashCode = System.identityHashCode(objects[i]);
            notAboveZero += hashCode <= 0 ? 1 : 0;
            table[Math.floorMod(hashCode, table.length)]++;
            hashCodes.add(hashCode);
        }
        System.out.println("not above zero: " + notAboveZero);
        System.out.println("nearly all differ: " + (hashCodes.size() > objects.length - 10));
        boolean even = true;
        for (int count : table) {
            even &= count > objects.length / table.length / 2;
        }
        System.out.println("spread over a table: " + even);

        int before = System.identityHashCode(objects[7]);
        System.gc();
        System.out.println("the same after a collection: " + (before == System.identityHashCode(objects[7])));

        Overrides overrides = new Overrides();
        System.out.println(overrides.hashCode() + ", by itself above zero: "
                + (System.identityHashCode(overrides) > 0));

        Map<Object, Integer> places = new IdentityHashMap<>();
        for (int i = 0; i < objects.length; i++) {
            places.put(objects[i], i);
        }
        System.out.println("found by identity: " + places.get(objects[12_345]) + " of " + places.size());
    }
}
