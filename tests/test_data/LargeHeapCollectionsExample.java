package samples.gc;

import java.lang.ref.PhantomReference;
import java.lang.ref.Reference;
import java.lang.ref.ReferenceQueue;
import java.lang.ref.SoftReference;
import java.lang.ref.WeakReference;
import java.util.ArrayList;
import java.util.HashMap;
import java.util.List;
import java.util.Map;

/**
 * Collections of a heap with hundreds of thousands of objects, where some threads of the VM work
 * together: trees, lists, maps, one large array, and references of each kind.
 */
public class LargeHeapCollectionsExample {
    static class Node {
        final int number;
        Node left;
        Node right;

        Node(int number, int deep) {
            this.number = number;
            if (deep > 0) {
                left = new Node(number * 2, deep - 1);
                right = new Node(number * 2 + 1, deep - 1);
            }
        }

        long sum() {
            return number + (left == null ? 0 : left.sum() * 3) + (right == null ? 0 : right.sum() * 5);
        }
    }

    static long check(Node[] trees, Map<Integer, List<String>> map, Object[] large) {
        long sum = 0;
        for (Node tree : trees) {
            sum = sum * 31 + tree.sum();
        }
        for (int i = 0; i < 2_000; i++) {
            for (String text : map.get(i)) {
                sum = sum * 7 + text.length() + text.charAt(0);
            }
        }
        for (Object element : large) {
            sum = sum * 3 + ((int[]) element)[0];
        }
        return sum;
    }

    public static void main(String[] args) throws InterruptedException {
        Node[] trees = new Node[40];
        Map<Integer, List<String>> map = new HashMap<>();
        Object[] large = new Object[100_000];
        for (int i = 0; i < trees.length; i++) {
            trees[i] = new Node(i, 11);
        }
        for (int i = 0; i < 2_000; i++) {
            List<String> texts = new ArrayList<>();
            for (int k = 0; k < 5; k++) {
                texts.add("text " + i * k);
            }
            map.put(i, texts);
        }
        for (int i = 0; i < large.length; i++) {
            large[i] = new int[] {i};
        }
        long before = check(trees, map, large);

        ReferenceQueue<Object> queue = new ReferenceQueue<>();
        List<Reference<Object>> weak = new ArrayList<>();
        List<Reference<Object>> soft = new ArrayList<>();
        List<Reference<Object>> phantom = new ArrayList<>();
        Object[] kept = new Object[3_000];
        for (int i = 0; i < 6_000; i++) {
            Object referent = new int[] {i};
            if (i % 2 == 0) {
                kept[i / 2] = referent;
            }
            weak.add(new WeakReference<>(referent, queue));
            soft.add(new SoftReference<>(referent));
            phantom.add(new PhantomReference<>(new int[] {i}, queue));
        }
        soft.subList(0, 3_000).clear();

        for (int round = 0; round < 3; round++) {
            // garbage among what stays: its references go to the objects of the next round
            Node[] garbage = new Node[10];
            for (int i = 0; i < garbage.length; i++) {
                garbage[i] = new Node(i, 10);
                trees[(round * 10 + i) % trees.length] = new Node((round * 10 + i) % trees.length, 11);
            }
            garbage = null;
            System.gc();
            System.out.println("as before: " + (check(trees, map, large) == before));
        }

        int cleared = 0;
        int wrong = 0;
        for (int i = 0; i < 6_000; i++) {
            Object referent = weak.get(i).get();
            // the soft references of the second half keep what they refer to
            boolean stays = i % 2 == 0 || i >= 3_000;
            cleared += referent == null ? 1 : 0;
            wrong += (referent != null) != stays || referent != null && ((int[]) referent)[0] != i ? 1 : 0;
        }
        System.out.println("weak references cleared: " + cleared + ", wrong: " + wrong);
        int queued = 0;
        while (queue.remove(queued < 7_500 ? 10_000 : 100) != null) {
            queued++;
        }
        System.out.println("queued: " + queued + " of " + (cleared + phantom.size()));
        System.out.println("kept: " + kept.length + " " + soft.size());
    }
}
